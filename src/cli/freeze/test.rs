use std::{
    path::{Path, PathBuf},
    process::Stdio,
};

use clap::Parser;

use super::*;
use crate::{
    cli::main::{self, MainCLIArgs},
    common::model::{Action, JobId, NixOptions, Order, OrderId, Origin},
    config::{Endpoint, Key},
    testing::{self, Harness, Served},
    ui::test::source,
};

const HOUR: Duration = Duration::from_secs(3600);
const THEIRS: FreezeId = FreezeId(1);

async fn machine(version: &str) -> Served {
    Served::serve(Harness::versioned(tempfile::tempdir().unwrap(), version).await).await
}

/// a machine whose daemon can be frozen, and the fleet of it alone
async fn lab() -> (Served, Fleet) {
    let served = machine("0.24.0").await;
    let fleet = testing::fleet(&[("lab", &served.endpoint)], &served.key);
    (served, fleet)
}

/// an endpoint where nothing listens
async fn nowhere() -> Endpoint {
    let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    Endpoint {
        host: "127.0.0.1".into(),
        port: closed.local_addr().unwrap().port(),
    }
}

fn frozen(served: &Served) -> Option<Freeze> {
    served.harness.engine.watch().borrow().frozen.clone()
}

async fn frozen_by_someone_else(served: &Served) -> Freeze {
    let engine = &served.harness.engine;
    let placed = engine.freeze(THEIRS, Origin::Follow, None, HOUR).await;
    match placed.unwrap() {
        FreezeReport::Frozen(freeze) => freeze,
        other => panic!("not frozen: {other:?}"),
    }
}

/// orders job `id`, which runs until released
async fn deploy(served: &Served, id: u64) {
    let order = Order {
        id: OrderId(id),
        source: source(),
        action: Action::Switch,
        options: NixOptions::default(),
        origin: Origin::Follow,
        now: false,
    };
    let admitted = served.harness.engine.deploy(order).await.unwrap();
    assert_eq!(admitted.unwrap().job, JobId(id));
}

/// a command that says it started and ends when it is told to
struct Script {
    dir: tempfile::TempDir,
}

impl Script {
    fn new() -> Self {
        Self {
            dir: tempfile::tempdir().unwrap(),
        }
    }

    fn started(&self) -> PathBuf {
        self.dir.path().join("started")
    }

    /// waits for [Script::end], then exits with `code`. it ends with a test
    /// that failed as well, as its directory goes.
    fn command(&self, code: i32) -> Vec<OsString> {
        let dir = self.dir.path().display();
        shell(&format!(
            "touch '{dir}/started'; while [ -e '{dir}/started' -a ! -e '{dir}/end' ]; do sleep 0.05; done; exit {code}"
        ))
    }

    fn end(&self) {
        std::fs::write(self.dir.path().join("end"), "").unwrap();
    }
}

fn shell(script: &str) -> Vec<OsString> {
    ["sh", "-c", script].map(OsString::from).into()
}

async fn appears(file: &Path) {
    tokio::time::timeout(Duration::from_secs(30), async {
        while !file.exists() {
            sleep(Duration::from_millis(20)).await;
        }
    })
    .await
    .unwrap_or_else(|_| panic!("{} never appears", file.display()));
}

/// [run] on its own task, as the test acts on the machine meanwhile
fn running(
    fleet: &Fleet,
    command: Vec<OsString>,
    lease: Lease,
) -> tokio::task::JoinHandle<Result<Exit>> {
    let fleet = fleet.clone();
    tokio::spawn(async move { run(&fleet, None, &command, &lease).await })
}

#[test]
fn a_freeze_takes_a_time_or_a_command_and_never_both() {
    let parse = |line: &[&str]| {
        let args = MainCLIArgs::try_parse_from([&["coeus", "freeze"], line].concat());
        args.map(|args| match args.command {
            main::Command::Freeze(args) => args,
            other => panic!("parsed as {other:?}"),
        })
    };

    let timed = parse(&["lab", "@nixos", "--for", "1d 2h", "--reason", "x"]).unwrap();
    assert_eq!(timed.targets, ["lab", "@nixos"]);
    assert_eq!(timed.lasts, Some(26 * HOUR));

    let wrapped = parse(&["lab", "--reason", "x", "--", "make", "--for"]).unwrap();
    assert_eq!(wrapped.targets, ["lab"]);
    assert_eq!(wrapped.command, ["make", "--for"]);

    assert!(parse(&["lab", "--for", "90m", "--extend"]).unwrap().extend);

    for refused in [
        &["lab"][..],
        &["--for", "1h"],
        &["lab", "--"],
        &["lab", "--for", "0s"],
        &["lab", "--for", "soon"],
        &["lab", "--extend"],
        &["lab", "--for", "1h", "--extend", "--reason", "x"],
        &["lab", "--for", "1h", "--", "make"],
        &["lab", "--extend", "--", "make"],
    ] {
        assert!(parse(refused).is_err(), "{refused:?}");
    }
    assert!(MainCLIArgs::try_parse_from(["coeus", "thaw"]).is_err());
}

#[tokio::test]
async fn a_timed_freeze_waits_for_the_jobs_there_and_stays() {
    let (served, fleet) = lab().await;
    deploy(&served, 1).await;
    deploy(&served, 2).await;

    let keeping = {
        let fleet = fleet.clone();
        tokio::spawn(async move { keep(&fleet, Some("benchmarks".into()), HOUR).await })
    };
    served.harness.until(|view| view.frozen.is_some()).await;
    served.harness.release.notify_one();
    served
        .harness
        .until(|view| {
            view.running
                .as_ref()
                .is_some_and(|job| job.summary.id == JobId(2))
        })
        .await;
    sleep(Duration::from_millis(500)).await;
    assert!(!keeping.is_finished(), "a job still runs");

    served.harness.release.notify_one();
    assert_eq!(keeping.await.unwrap().unwrap(), Exit::Success);
    let freeze = frozen(&served).expect("the freeze outlives the command");
    assert_eq!(freeze.reason.as_deref(), Some("benchmarks"));
    assert_eq!(freeze.since.until(freeze.until), HOUR);
    served.stop();
}

#[tokio::test]
async fn a_machine_thawed_while_its_job_runs_is_not_reported_frozen() {
    let (served, fleet) = lab().await;
    deploy(&served, 1).await;

    let keeping = tokio::spawn(async move { keep(&fleet, None, HOUR).await });
    served.harness.until(|view| view.frozen.is_some()).await;
    served.harness.engine.thaw(None).await.unwrap();
    assert_eq!(keeping.await.unwrap().unwrap(), Exit::Unreached);
    served.stop();
}

#[tokio::test]
async fn a_timed_freeze_keeps_what_it_got_when_others_refuse() {
    let key = Key::generate();
    let served = async |version| {
        let harness = Harness::versioned(tempfile::tempdir().unwrap(), version).await;
        Served::keyed(harness, key.clone()).await
    };
    let (free, taken, old) = (
        served("0.24.0").await,
        served("0.24.0").await,
        served("0.23.5").await,
    );
    let theirs = frozen_by_someone_else(&taken).await;

    let gone = nowhere().await;
    for (name, endpoint) in [
        ("taken", &taken.endpoint),
        ("old", &old.endpoint),
        ("gone", &gone),
    ] {
        let fleet = testing::fleet(&[("free", &free.endpoint), (name, endpoint)], &key);
        assert_eq!(
            keep(&fleet, None, HOUR).await.unwrap(),
            Exit::Unreached,
            "{name}"
        );
        assert!(frozen(&free).is_some(), "{name}");
        free.harness.engine.thaw(None).await.unwrap();
    }
    assert_eq!(frozen(&taken), Some(theirs));
    assert_eq!(frozen(&old), None);
    for served in [free, taken, old] {
        served.stop();
    }
}

#[tokio::test]
async fn anyone_extends_and_lifts_the_freeze_in_place() {
    let (served, fleet) = lab().await;
    assert_eq!(extend(&fleet, HOUR).await, Exit::Unreached);
    assert_eq!(frozen(&served), None, "extending freezes nothing");
    assert_eq!(thaw(&fleet).await, Exit::Success, "it is thawed already");

    let theirs = frozen_by_someone_else(&served).await;
    assert_eq!(extend(&fleet, 2 * HOUR).await, Exit::Success);
    assert!(frozen(&served).unwrap().until > theirs.until);
    assert_eq!(thaw(&fleet).await, Exit::Success);
    assert_eq!(frozen(&served), None);

    let nobody = testing::fleet(&[("gone", &nowhere().await)], &served.key);
    assert_eq!(thaw(&nobody).await, Exit::Unreached);
    assert_eq!(extend(&nobody, HOUR).await, Exit::Unreached);
    served.stop();
}

#[tokio::test]
async fn a_command_runs_on_a_frozen_and_idle_machine_and_its_exit_code_comes_back() {
    let (served, fleet) = lab().await;
    deploy(&served, 1).await;

    let script = Script::new();
    let run = running(&fleet, script.command(7), Lease::default());
    served.harness.until(|view| view.frozen.is_some()).await;
    sleep(Duration::from_millis(500)).await;
    assert!(!script.started().exists(), "a job still runs");

    served.harness.release.notify_one();
    appears(&script.started()).await;
    let freeze = frozen(&served).expect("frozen while the command runs");
    assert_eq!(freeze.since.until(freeze.until), Lease::default().lasts);

    script.end();
    assert_eq!(run.await.unwrap().unwrap(), Exit::Code(7));
    assert_eq!(frozen(&served), None);
    served.stop();
}

#[tokio::test]
async fn nothing_runs_unless_every_machine_is_frozen() {
    let key = Key::generate();
    let served = async |version| {
        let harness = Harness::versioned(tempfile::tempdir().unwrap(), version).await;
        Served::keyed(harness, key.clone()).await
    };
    let (free, taken, old) = (
        served("0.24.0").await,
        served("0.24.0").await,
        served("0.23.5").await,
    );
    let theirs = frozen_by_someone_else(&taken).await;

    let gone = nowhere().await;
    for (name, endpoint) in [
        ("taken", &taken.endpoint),
        ("old", &old.endpoint),
        ("gone", &gone),
    ] {
        let script = Script::new();
        script.end();
        let fleet = testing::fleet(&[("free", &free.endpoint), (name, endpoint)], &key);
        let command = script.command(0);
        let exit = run(&fleet, None, &command, &Lease::default()).await;
        assert_eq!(exit.unwrap(), Exit::Unreached, "{name}");
        assert!(!script.started().exists(), "{name}");
        assert_eq!(frozen(&free), None, "{name}");
    }
    assert_eq!(frozen(&taken), Some(theirs));
    for served in [free, taken, old] {
        served.stop();
    }
}

#[tokio::test]
async fn a_machine_thawed_before_the_command_started_keeps_it_from_running() {
    let (served, fleet) = lab().await;
    deploy(&served, 1).await;

    let script = Script::new();
    script.end();
    let run = running(&fleet, script.command(0), Lease::default());
    served.harness.until(|view| view.frozen.is_some()).await;
    served.harness.engine.thaw(None).await.unwrap();
    assert_eq!(run.await.unwrap().unwrap(), Exit::Unreached);
    assert!(!script.started().exists());
    served.stop();
}

fn short() -> Lease {
    Lease {
        lasts: Duration::from_secs(60),
        renewed_every: Duration::from_millis(100),
    }
}

#[tokio::test]
async fn the_lease_is_put_off_for_as_long_as_the_command_runs() {
    let (served, fleet) = lab().await;
    let script = Script::new();
    let run = running(&fleet, script.command(0), short());
    appears(&script.started()).await;

    let mut end = frozen(&served).unwrap().until;
    for _ in 0..3 {
        let later = |view: &crate::common::model::MachineView| {
            view.frozen
                .as_ref()
                .is_some_and(|freeze| freeze.until > end)
        };
        end = served.harness.until(later).await.frozen.unwrap().until;
    }

    script.end();
    assert_eq!(run.await.unwrap().unwrap(), Exit::Code(0));
    assert_eq!(frozen(&served), None);
    served.stop();
}

#[tokio::test]
async fn a_machine_someone_took_over_is_left_to_them() {
    let (served, fleet) = lab().await;
    let script = Script::new();
    let run = running(&fleet, script.command(0), short());
    appears(&script.started()).await;

    served.harness.engine.thaw(None).await.unwrap().unwrap();
    let theirs = frozen_by_someone_else(&served).await;
    // a few renewals
    sleep(Duration::from_millis(500)).await;
    assert!(!run.is_finished(), "the command goes on");

    script.end();
    assert_eq!(run.await.unwrap().unwrap(), Exit::Code(0));
    assert_eq!(frozen(&served), Some(theirs));
    served.stop();
}

#[tokio::test]
async fn a_command_that_dies_or_never_starts_exits_as_a_shell_has_it() {
    let (served, fleet) = lab().await;
    for (command, code) in [
        (shell("kill -KILL $$"), 137),
        (vec!["/nowhere/to/be/found".into()], 127),
    ] {
        let exit = run(&fleet, None, &command, &Lease::default()).await;
        assert_eq!(exit.unwrap(), Exit::Code(code));
        assert_eq!(frozen(&served), None);
    }
    served.stop();
}

/// signals reach a whole process, so this test runs itself again as a child
/// process that holds the machine served here, for the signals to go to
#[tokio::test]
async fn a_signal_never_ends_it_before_the_command_and_the_thaw() {
    const MACHINE: &str = "COEUS_TEST_FREEZE_MACHINE";
    const SCRIPT: &str = "COEUS_TEST_FREEZE_SCRIPT";
    if let Ok(machine) = std::env::var(MACHINE) {
        let (port, key) = machine.split_once(' ').unwrap();
        let endpoint = Endpoint {
            host: "127.0.0.1".into(),
            port: port.parse().unwrap(),
        };
        let fleet = testing::fleet(&[("lab", &endpoint)], &key.parse().unwrap());
        let command = shell(&std::env::var(SCRIPT).unwrap());
        let exit = run(&fleet, None, &command, &Lease::default()).await;
        std::process::exit(exit.unwrap().code());
    }

    let (served, _) = lab().await;
    let name = "cli::freeze::test::a_signal_never_ends_it_before_the_command_and_the_thaw";
    let hold = |script: &str| {
        Command::new(std::env::current_exe().unwrap())
            .args([name, "--exact", "--test-threads=1"])
            .env(
                MACHINE,
                format!("{} {}", served.endpoint.port, served.key.to_hex()),
            )
            .env(SCRIPT, script)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()
            .unwrap()
    };
    let ends = async |mut child: Child| {
        let ended = tokio::time::timeout(Duration::from_secs(30), child.wait());
        ended.await.expect("it never ends").unwrap().code()
    };

    // while it waits for a job, a signal ends it
    deploy(&served, 1).await;
    let dir = tempfile::tempdir().unwrap();
    let started = dir.path().join("started");
    let touch = format!("touch '{}'", started.display());
    for (signal, code) in [(Signal::INT, 130), (Signal::TERM, 143)] {
        let child = hold(&touch);
        served.harness.until(|view| view.frozen.is_some()).await;
        pass_on(&child, signal);
        assert_eq!(ends(child).await, Some(code));
        assert_eq!(frozen(&served), None);
        assert!(!started.exists());
    }
    served.harness.release.notify_one();
    served.harness.until(|view| view.running.is_none()).await;

    // while the command runs, ctrl-c is the command's, and SIGTERM is passed on
    let child = hold(&format!(
        "trap 'exit 9' TERM; {touch}; while [ -e '{}' ]; do sleep 0.05; done",
        started.display()
    ));
    appears(&started).await;
    pass_on(&child, Signal::INT);
    sleep(Duration::from_millis(300)).await;
    assert!(frozen(&served).is_some(), "the command goes on");
    pass_on(&child, Signal::TERM);
    assert_eq!(ends(child).await, Some(9));
    assert_eq!(frozen(&served), None);
    served.stop();
}
