use std::num::NonZeroUsize;

use crate::{
    cli::{
        deployment::{Deployment, Following},
        dispatch::Shipment,
        exit::Exit,
        rollout::{Rollout, Step},
    },
    client::Unreach,
    common::model::{
        Action, FreezeId, Hostname, JobState, NixOptions, Order, OrderId, Origin, Outcome,
        Rejection,
    },
    testing::{Harness, Served, fleet},
    ui::{
        Board,
        board::{Ordering, Verdict},
        test::{admit, freeze, order_board, show, source, summary, view},
    },
};

fn hosts(names: &[&str]) -> Vec<Hostname> {
    names.iter().map(|name| name.parse().unwrap()).collect()
}

/// settles `name` the way a machine would: admitted, then finished
fn finish(board: &mut Board, name: &str, outcome: Outcome) {
    admit(board, name, 12);
    show(
        board,
        view(name, None, vec![summary(12, JobState::Finished(outcome))]),
    );
}

#[test]
fn exit_codes_follow_the_ci_contract() {
    use Verdict::*;
    assert_eq!(Exit::of([Done, Done], false), Exit::Success);
    assert_eq!(Exit::of([Done, Failed, Unreachable], false), Exit::Failed);
    assert_eq!(Exit::of([Done, Unreachable], false), Exit::Unreached);
    assert_eq!(Exit::of([Done, Unreachable], true), Exit::Success);
    assert_eq!(Exit::of([Done, Frozen], false), Exit::Unreached);
    assert_eq!(Exit::of([Done, Frozen], true), Exit::Success);
    assert_eq!(Exit::of([Frozen, Failed], true), Exit::Failed);
    assert_eq!(Exit::of([Rejected], true), Exit::Unreached);
    assert_eq!(Exit::of([Held], false), Exit::Failed);
    assert_eq!(
        [Exit::Success, Exit::Failed, Exit::Unreached].map(Exit::code),
        [0, 1, 2]
    );
}

#[test]
fn waves_put_canaries_first_then_batches() {
    let all = hosts(&["altar", "lab", "oracle-1", "oracle-2", "oracle-3"]);
    let rollout = Rollout::plan(&all, &hosts(&["lab"]), NonZeroUsize::new(2), 0, false).unwrap();

    assert_eq!(
        rollout.waves(),
        [
            hosts(&["lab"]),
            hosts(&["altar", "oracle-1"]),
            hosts(&["oracle-2", "oracle-3"]),
        ]
    );

    let single = Rollout::plan(&all, &[], None, 0, false).unwrap();
    assert_eq!(single.waves(), std::slice::from_ref(&all));
    assert!(Rollout::plan(&all, &hosts(&["desktop"]), None, 0, false).is_err());
}

#[test]
fn the_next_wave_waits_for_the_last_and_stops_past_the_budget() {
    let names = ["lab", "altar", "oracle"];
    let mut board = order_board(&names);
    let mut rollout = Rollout::plan(
        &hosts(&names),
        &hosts(&["lab"]),
        NonZeroUsize::new(1),
        0,
        false,
    )
    .unwrap();

    assert_eq!(
        rollout.advance(&board),
        Step::Order {
            wave: 1,
            hosts: hosts(&["lab"])
        }
    );
    assert_eq!(rollout.advance(&board), Step::Wait);

    finish(&mut board, "lab", Outcome::Succeeded);
    assert_eq!(
        rollout.advance(&board),
        Step::Order {
            wave: 2,
            hosts: hosts(&["altar"])
        }
    );

    finish(&mut board, "altar", Outcome::Interrupted);
    assert_eq!(rollout.advance(&board), Step::Stop(hosts(&["oracle"])));

    board.order(&"oracle".parse().unwrap(), Ordering::Held);
    assert_eq!(rollout.advance(&board), Step::Done);
    assert!(board.is_settled());
}

#[test]
fn a_failure_budget_lets_the_rollout_continue() {
    let names = ["lab", "altar"];
    let mut board = order_board(&names);
    let mut rollout = Rollout::plan(&hosts(&names), &hosts(&["lab"]), None, 1, false).unwrap();

    rollout.advance(&board);
    finish(&mut board, "lab", Outcome::Cancelled);
    assert_eq!(
        rollout.advance(&board),
        Step::Order {
            wave: 2,
            hosts: hosts(&["altar"])
        }
    );
}

/// what a rollout does once its canary, `lab`, answered with `ordering`
fn after_the_canary(ordering: Ordering, skip_unreachable: bool) -> Step {
    let names = ["lab", "altar"];
    let mut board = order_board(&names);
    let canary = hosts(&["lab"]);
    let mut rollout = Rollout::plan(&hosts(&names), &canary, None, 0, skip_unreachable).unwrap();
    rollout.advance(&board);
    board.order(&canary[0], ordering);
    rollout.advance(&board)
}

#[test]
fn a_frozen_canary_counts_as_one_out_of_reach() {
    let frozen = || Ordering::Rejected(Rejection::Frozen(freeze()));
    let unreachable = || Ordering::Unreachable(Unreach::Failed("no answer".into()));
    let next = Step::Order {
        wave: 2,
        hosts: hosts(&["altar"]),
    };

    for ordering in [&frozen as &dyn Fn() -> Ordering, &unreachable] {
        assert_eq!(after_the_canary(ordering(), true), next);
        assert_eq!(
            after_the_canary(ordering(), false),
            Step::Stop(hosts(&["altar"]))
        );
    }
    let refused = Ordering::Rejected(Rejection::Restarting);
    assert_eq!(
        after_the_canary(refused, true),
        Step::Stop(hosts(&["altar"]))
    );
}

#[tokio::test]
async fn an_order_a_frozen_machine_refused_ends_the_same_however_it_is_followed() {
    let harness = Harness::versioned(tempfile::tempdir().unwrap(), "0.24.0").await;
    let served = Served::serve(harness).await;
    let hour = std::time::Duration::from_secs(3600);
    let engine = &served.harness.engine;
    let placed = engine.freeze(FreezeId(9), Origin::Follow, None, hour).await;
    placed.unwrap();

    for following in [
        Following::Detach,
        Following::Attach,
        Following::Board { live: false },
    ] {
        for (skip_unreachable, exit) in [(false, Exit::Unreached), (true, Exit::Success)] {
            let fleet = fleet(&[("lab", &served.endpoint)], &served.key);
            let deployment = Deployment {
                rollout: Rollout::plan(fleet.hosts(), &[], None, 0, skip_unreachable).unwrap(),
                fleet,
                shipment: Shipment::order(Order {
                    id: OrderId::random(),
                    source: source(),
                    action: Action::Switch,
                    options: NixOptions::default(),
                    origin: Origin::Follow,
                    now: false,
                }),
                following,
                notify: false,
                skip_unreachable,
                push: None,
            };
            assert_eq!(
                deployment.run().await.unwrap(),
                exit,
                "{following:?}, skip {skip_unreachable}"
            );
        }
    }
    served.stop();
}

#[test]
fn rollback_skips_generations_that_hold_the_running_system() {
    use crate::{
        cli::commands::rollback::previous,
        common::model::{Generation, Timestamp},
    };

    let generation = |number, name: &str, current| Generation {
        number,
        toplevel: format!("/nix/store/{}-{name}", "a".repeat(32))
            .parse()
            .unwrap(),
        created_at: Timestamp(0),
        current,
        booted: false,
    };
    let host: Hostname = "altar".parse().unwrap();

    let generations = [
        generation(19, "darwin-system-a", true),
        generation(18, "darwin-system-a", false),
        generation(17, "darwin-system-b", false),
        generation(16, "darwin-system-a", false),
    ];
    assert_eq!(previous(&host, &generations).unwrap().number, 17);

    let generations = [
        generation(2, "darwin-system-a", true),
        generation(1, "darwin-system-a", false),
    ];
    assert!(previous(&host, &generations).is_err());
}

#[test]
fn deploy_pins_a_commit_and_names_its_branch() {
    use clap::Parser;

    use crate::cli::main::{Command, MainCLIArgs};

    let sha = "caf4e2b9a1d6c3e8f0b2a4c6d8e0f1a3b5c7d9e1";
    let args =
        MainCLIArgs::try_parse_from(["coeus", "deploy", "@all", "--rev", sha, "--ref", "main"])
            .expect("CI orders a commit together with its branch");
    let Command::Deploy(deploy) = args.command else {
        panic!("parsed as another command");
    };
    assert_eq!(deploy.rev.map(|rev| rev.to_string()).as_deref(), Some(sha));
    assert_eq!(deploy.git_ref.as_deref(), Some("main"));

    assert!(
        MainCLIArgs::try_parse_from(["coeus", "deploy", "--local", ".", "--ref", "main"]).is_err()
    );
}
