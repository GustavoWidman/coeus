//! cloudflared, running only while the host is ready

use std::{
    os::unix::fs::PermissionsExt,
    path::{Path, PathBuf},
    time::Duration,
};

use tokio::{sync::watch, task::JoinHandle, time::Instant};
use tokio_util::sync::CancellationToken;

use crate::{
    config::TunnelSettings,
    web::connector::{self, Command, Connector, Event, Timing},
};

const SECOND: Duration = Duration::from_secs(1);

/// feeds `events`, each `at` seconds after the start, and returns the
/// commands they drew, by second
fn drive(events: &[(u64, Event)]) -> (Connector, Vec<(u64, Command)>) {
    let start = Instant::now();
    let mut state = Connector::Stopped;
    let mut commands = Vec::new();
    for (at, event) in events {
        let (next, command) = state.on(*event, start + SECOND * *at as u32, &Timing::DEFAULT);
        state = next;
        commands.extend(command.map(|command| (*at, command)));
    }
    (state, commands)
}

#[test]
fn cloudflared_runs_from_rising_until_falling_and_is_killed_if_it_lingers() {
    use {Command::*, Event::*};

    let (state, commands) = drive(&[(0, Rose), (10, Fell), (24, Tick), (25, Tick), (25, Exited)]);
    assert_eq!(commands, [(0, Spawn), (10, Term), (25, Kill)]);
    assert_eq!(state, Connector::Stopped);

    let (state, commands) = drive(&[(0, Rose), (10, Fell), (12, Exited), (30, Tick)]);
    assert_eq!(commands, [(0, Spawn), (10, Term)], "it left in time");
    assert_eq!(state, Connector::Stopped);
}

#[test]
fn a_host_ready_again_while_cloudflared_leaves_starts_another_once_it_is_gone() {
    use {Command::*, Event::*};

    let (state, commands) = drive(&[(0, Rose), (10, Fell), (11, Rose), (12, Exited)]);
    assert_eq!(commands, [(0, Spawn), (10, Term), (12, Spawn)]);
    assert!(matches!(state, Connector::Running { .. }));

    let (state, commands) = drive(&[(0, Rose), (10, Fell), (11, Rose), (11, Fell), (12, Exited)]);
    assert_eq!(commands, [(0, Spawn), (10, Term)], "not if it fell again");
    assert_eq!(state, Connector::Stopped);
}

#[test]
fn a_cloudflared_that_dies_while_ready_restarts_after_1_2_5_then_10_s() {
    use Event::*;

    let start = Instant::now();
    let mut state = Connector::Stopped.on(Rose, start, &Timing::DEFAULT).0;
    let mut now = start;
    let mut waits = Vec::new();
    for _ in 0..6 {
        now += SECOND;
        state = state.on(Exited, now, &Timing::DEFAULT).0;
        let wake = state.wake().unwrap();
        assert_eq!(
            state.on(Tick, wake - Duration::from_millis(1), &Timing::DEFAULT),
            (state, None),
            "not before its time"
        );
        let (next, command) = state.on(Tick, wake, &Timing::DEFAULT);
        assert_eq!(command, Some(Command::Spawn));
        waits.push((wake - now).as_secs());
        (state, now) = (next, wake);
    }
    assert_eq!(waits, [1, 2, 5, 10, 10, 10]);

    now += Timing::DEFAULT.settled;
    state = state.on(Exited, now, &Timing::DEFAULT).0;
    assert_eq!(
        state.wake(),
        Some(now + SECOND),
        "one that ran a while dies as the first"
    );

    assert_eq!(
        state.on(Fell, now, &Timing::DEFAULT),
        (Connector::Stopped, None)
    );
}

#[test]
fn nothing_runs_while_the_host_is_not_ready() {
    use Event::*;

    let (state, commands) = drive(&[(0, Fell), (1, Tick), (2, Exited)]);
    assert_eq!((state, commands), (Connector::Stopped, vec![]));
}

/// a stand-in for cloudflared that sets its signal handling, marks when it
/// started in `started.<pid>`, logs its pid and arguments to `$LOG`, then runs
/// `then`. the handling comes first, so a signal sent once "start" is logged
/// always meets it
struct Stub {
    dir: tempfile::TempDir,
}

impl Stub {
    fn new(then: &str) -> Self {
        Self::trapping("", then)
    }

    fn trapping(trap: &str, then: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let program = dir.path().join("cloudflared");
        let script = format!(
            "#!/bin/sh\nLOG=\"$(dirname \"$0\")/log\"\n{trap}\n: > \"$(dirname \"$0\")/started.$$\"\necho \"start $$ $*\" >> \"$LOG\"\n{then}\n"
        );
        std::fs::write(&program, script).unwrap();
        std::fs::set_permissions(&program, std::fs::Permissions::from_mode(0o755)).unwrap();
        Self { dir }
    }

    /// logs "term" on SIGTERM and leaves
    fn polite() -> Self {
        Self::trapping(
            "trap 'echo term >> \"$LOG\"; exit 0' TERM",
            "while :; do sleep 0.02; done",
        )
    }

    /// logs "term" on SIGTERM and carries on
    fn stubborn() -> Self {
        Self::trapping(
            "trap 'echo term >> \"$LOG\"' TERM",
            "while :; do sleep 0.02; done",
        )
    }

    fn program(&self) -> PathBuf {
        self.dir.path().join("cloudflared")
    }

    fn lines(&self) -> Vec<String> {
        std::fs::read_to_string(self.dir.path().join("log"))
            .unwrap_or_default()
            .lines()
            .map(str::to_owned)
            .collect()
    }

    /// waits for the log to hold `count` lines
    async fn until(&self, count: usize) -> Vec<String> {
        tokio::time::timeout(5 * SECOND, async {
            loop {
                let lines = self.lines();
                if lines.len() >= count {
                    return lines;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .unwrap_or_else(|_| panic!("the log holds only {:?}", self.lines()))
    }

    /// when the process that logged `line` started, by its own mark rather
    /// than by when a poll of the log noticed it
    fn started(&self, line: &str) -> std::time::SystemTime {
        let pid = line.split_whitespace().nth(1).unwrap();
        std::fs::metadata(self.dir.path().join(format!("started.{pid}")))
            .unwrap()
            .modified()
            .unwrap()
    }

    fn pid(line: &str) -> rustix::process::Pid {
        let pid = line.split(' ').nth(1).unwrap().parse().unwrap();
        rustix::process::Pid::from_raw(pid).unwrap()
    }
}

fn alive(pid: rustix::process::Pid) -> bool {
    rustix::process::test_kill_process(pid).is_ok()
}

const QUICK: Timing = Timing {
    grace: Duration::from_millis(200),
    kill_after: Duration::from_millis(400),
    restarts: [
        Duration::from_millis(100),
        Duration::from_millis(200),
        Duration::from_millis(400),
        Duration::from_millis(800),
    ],
    settled: Duration::from_secs(60),
};

struct Running {
    ready: watch::Sender<bool>,
    stop: CancellationToken,
    task: JoinHandle<()>,
}

fn supervise(program: PathBuf, config: &Path) -> Running {
    let (ready, receiver) = watch::channel(false);
    let stop = CancellationToken::new();
    let config = config.to_owned();
    let task = tokio::spawn({
        let stop = stop.clone();
        async move { connector::run(&program, &config, QUICK, receiver, stop).await }
    });
    Running { ready, stop, task }
}

#[tokio::test]
async fn cloudflared_starts_on_rising_with_its_config_and_leaves_on_sigterm() {
    let stub = Stub::polite();
    let running = supervise(stub.program(), Path::new("/run/coeus-web/cloudflared.json"));

    running.ready.send_replace(true);
    let lines = stub.until(1).await;
    let pid = Stub::pid(&lines[0]);
    let args = lines[0].splitn(3, ' ').nth(2).unwrap();
    assert_eq!(
        args,
        "tunnel --config /run/coeus-web/cloudflared.json --no-autoupdate --protocol quic \
         --grace-period 200ms run"
    );

    running.ready.send_replace(false);
    assert_eq!(stub.until(2).await[1], "term");
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!alive(pid));

    running.stop.cancel();
    tokio::time::timeout(SECOND, running.task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stub.lines().len(), 2, "nothing started again");
}

#[tokio::test]
async fn a_cloudflared_that_ignores_sigterm_is_killed_after_the_grace_period() {
    let stub = Stub::stubborn();
    let running = supervise(stub.program(), Path::new("config.json"));

    running.ready.send_replace(true);
    let pid = Stub::pid(&stub.until(1).await[0]);
    let fell = Instant::now();
    running.ready.send_replace(false);
    assert_eq!(stub.until(2).await[1], "term");

    while alive(pid) {
        assert!(
            fell.elapsed() < SECOND,
            "still alive after {:?}",
            fell.elapsed()
        );
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert!(
        fell.elapsed() >= QUICK.kill_after,
        "killed after {:?}, before its grace period was up",
        fell.elapsed()
    );
}

#[tokio::test]
async fn a_cloudflared_that_keeps_dying_restarts_ever_more_slowly() {
    let stub = Stub::new("exit 1");
    let running = supervise(stub.program(), Path::new("config.json"));

    running.ready.send_replace(true);
    let starts: Vec<_> = stub
        .until(4)
        .await
        .iter()
        .take(4)
        .map(|line| stub.started(line))
        .collect();
    let gaps: Vec<Duration> = starts
        .windows(2)
        .map(|pair| pair[1].duration_since(pair[0]).unwrap())
        .collect();
    for (gap, wait) in gaps.iter().zip(QUICK.restarts) {
        assert!(
            *gap >= wait,
            "restarted after {gap:?}, sooner than {wait:?}"
        );
    }

    running.ready.send_replace(false);
    tokio::time::sleep(2 * QUICK.restarts[3]).await;
    let count = stub.lines().len();
    tokio::time::sleep(2 * QUICK.restarts[3]).await;
    assert_eq!(stub.lines().len(), count, "no restarts once not ready");
}

#[tokio::test]
async fn stopping_coeus_web_stops_cloudflared_and_waits_for_it() {
    let stub = Stub::polite();
    let running = supervise(stub.program(), Path::new("config.json"));

    running.ready.send_replace(true);
    let pid = Stub::pid(&stub.until(1).await[0]);
    running.stop.cancel();
    tokio::time::timeout(SECOND, running.task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stub.lines()[1], "term");
    assert!(!alive(pid));
}

#[tokio::test]
async fn a_cloudflared_that_cannot_start_is_tried_again() {
    let running = supervise(
        PathBuf::from("/nonexistent/cloudflared"),
        Path::new("c.json"),
    );
    running.ready.send_replace(true);
    tokio::time::sleep(Duration::from_millis(50)).await;
    running.ready.send_replace(false);
    running.stop.cancel();
    tokio::time::timeout(SECOND, running.task)
        .await
        .unwrap()
        .unwrap();
}

#[test]
fn the_config_points_the_tunnel_at_the_origin_socket() {
    let dir = tempfile::tempdir().unwrap();
    let socket = dir.path().join("origin.sock");
    let tunnel = TunnelSettings {
        id: "97355560-d822-4fcf-9fe7-e359a026ff85".into(),
        credentials_file: "/run/credentials/coeus-web.service/tunnel".into(),
        cloudflared: "cloudflared".into(),
    };
    let path = connector::configure(&tunnel, &socket).unwrap();
    assert_eq!(path, dir.path().join("cloudflared.json"));

    let config: serde_json::Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
    assert_eq!(
        config,
        serde_json::json!({
            "tunnel": "97355560-d822-4fcf-9fe7-e359a026ff85",
            "credentials-file": "/run/credentials/coeus-web.service/tunnel",
            "ingress": [{ "service": format!("unix:{}", socket.display()) }],
        })
    );
}

/// what the log gets of `lines`
async fn relayed(lines: &str) -> String {
    let mut log = Vec::new();
    connector::relay(lines.as_bytes(), &mut log).await;
    String::from_utf8(log).unwrap()
}

#[tokio::test]
async fn a_browser_that_goes_away_leaves_nothing_in_the_log() {
    let log = relayed(
        r#"2026-01-01T00:00:00Z INF Registered tunnel connection connIndex=1 event=0
2026-01-01T00:00:01Z ERR  error="stream 169 canceled by remote with error code 0" connIndex=1 event=1 ingressRule=0
2026-01-01T00:00:01Z ERR Request failed error="stream 169 canceled by remote with error code 0" connIndex=1 dest=https://coeus.example.com/api/stream event=0 type=http
2026-01-01T00:00:02Z ERR  error="Incoming request ended abruptly: context canceled" connIndex=3 event=1 ingressRule=0
2026-01-01T00:00:02Z ERR Request failed error="Incoming request ended abruptly: context canceled" connIndex=3 dest=https://coeus.example.com/api/logs?q=a type=http
2026-01-01T00:00:03Z ERR Request failed error="Error writing response header: stream 5 canceled by remote with error code 0" connIndex=1 type=http
"#,
    )
    .await;
    assert_eq!(
        log,
        "2026-01-01T00:00:00Z INF Registered tunnel connection connIndex=1 event=0\n"
    );
}

#[tokio::test]
async fn what_goes_wrong_in_the_tunnel_stays_in_the_log() {
    let lines = r#"2026-01-01T00:00:00Z ERR Request failed error="Unable to reach the origin service: dial unix /run/coeus-web/origin.sock: connect: no such file or directory" connIndex=1 type=http
2026-01-01T00:00:01Z ERR Request failed error="stream 7 canceled by remote with error code 268" connIndex=1 type=http
2026-01-01T00:00:02Z ERR Failed to dial a quic connection error="failed to dial to edge with quic: timeout: no recent network activity" connIndex=0
2026-01-01T00:00:03Z ERR Serve tunnel error error="datagram manager error: timeout: no recent network activity" connIndex=2
2026-01-01T00:00:03Z INF Retrying connection in up to 2s connIndex=2
2026-01-01T00:00:03Z ERR Connection terminated error="datagram manager error: timeout: no recent network activity" connIndex=2
2026-01-01T00:00:04Z ERR Connection terminated connIndex=3
a last line without an end"#;
    assert_eq!(relayed(lines).await, lines);
}

#[tokio::test]
async fn a_cloudflared_told_to_leave_does_not_log_its_connections_ending() {
    let log = relayed(
        r#"2026-01-01T00:00:00Z ERR Connection terminated connIndex=0
2026-01-01T00:00:01Z INF Initiating graceful shutdown due to signal terminated ...
2026-01-01T00:00:01Z ERR Serve tunnel error error="control stream error: Error shutting down control stream: rpc: connection closed" connIndex=2
2026-01-01T00:00:01Z INF Retrying connection in up to 2s connIndex=1 event=0
2026-01-01T00:00:01Z ERR Connection terminated connIndex=1
2026-01-01T00:00:01Z ERR no more connections active and exiting
2026-01-01T00:00:02Z ERR Request failed error="Unable to reach the origin service" connIndex=1
2026-01-01T00:00:02Z INF Tunnel server stopped
"#,
    )
    .await;
    assert_eq!(
        log,
        r#"2026-01-01T00:00:00Z ERR Connection terminated connIndex=0
2026-01-01T00:00:01Z INF Initiating graceful shutdown due to signal terminated ...
2026-01-01T00:00:02Z ERR Request failed error="Unable to reach the origin service" connIndex=1
2026-01-01T00:00:02Z INF Tunnel server stopped
"#
    );
}

/// a pipe holds 64 KiB, and a program that fills one stops until it is read
#[tokio::test]
async fn cloudflared_may_log_more_than_a_pipe_holds() {
    let stub = Stub::new(
        r#"yes '2026-01-01T00:00:00Z ERR  error="stream 1 canceled by remote with error code 0"' | head -n 4000 >&2
echo "wrote $?" >> "$LOG""#,
    );
    let running = supervise(stub.program(), Path::new("config.json"));

    running.ready.send_replace(true);
    assert_eq!(stub.until(2).await[1], "wrote 0");
}
