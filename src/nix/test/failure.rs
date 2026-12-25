use super::FAILING;
use crate::nix::*;

const SPROCKET: &str = "/nix/store/00000000000000000000000000000001-sprocket-1.2.drv";
const GEARBOX: &str = "/nix/store/00000000000000000000000000000002-gearbox-0.4.drv";

fn build(exit_code: Option<i32>, reason: Option<&str>) -> Fault {
    Fault::Build(BuildFault {
        drv: SPROCKET.into(),
        exit_code,
        reason: reason.map(Into::into),
    })
}

fn blocked(drvs: &[&str]) -> Fault {
    Fault::Blocked(drvs.iter().map(|&drv| drv.into()).collect())
}

/// every way nix says a build did not happen, and what is read of it
#[test]
fn reads_both_formats_of_a_failed_build() {
    let cases = [
        (
            format!(
                "error: builder for '{SPROCKET}' failed with exit code 1;\n       last 10 log lines:\n       > cc main.c\n       For full logs, run 'nix log {SPROCKET}'."
            ),
            build(Some(1), None),
            "sprocket-1.2 failed to build",
        ),
        (
            format!(
                "\u{1b}[31;1merror:\u{1b}[0m Cannot build '\u{1b}[35;1m{SPROCKET}\u{1b}[0m'.\n       Reason: \u{1b}[31;1mbuilder failed with exit code 127\u{1b}[0m.\n       Output paths:\n         /nix/store/00000000000000000000000000000009-sprocket-1.2\n       Last 1 log lines:\n       > cc main.c\n       For full logs, run:\n         nix log {SPROCKET}"
            ),
            build(Some(127), None),
            "sprocket-1.2 failed to build",
        ),
        (
            format!("error: builder for '{SPROCKET}' failed due to signal 9 (Killed);"),
            build(None, Some("builder failed due to signal 9 (Killed)")),
            "sprocket-1.2 failed to build",
        ),
        (
            format!(
                "error: Cannot build '{SPROCKET}'.\n       Reason: timed out after 3600 seconds."
            ),
            build(None, Some("timed out after 3600 seconds")),
            "sprocket-1.2 failed to build",
        ),
        (
            format!("error: building of '{SPROCKET}' timed out after 60 seconds of silence"),
            build(None, Some("timed out after 60 seconds of silence")),
            "sprocket-1.2 failed to build",
        ),
        (
            format!(
                "error: hash mismatch in fixed-output derivation '{SPROCKET}':\n         specified: sha256-AAAA\n            got:    sha256-BBBB"
            ),
            build(None, Some("its hash is not the one specified")),
            "sprocket-1.2 failed to build",
        ),
        (
            format!("error: 1 dependencies of derivation '{GEARBOX}' failed to build"),
            blocked(&[GEARBOX]),
            "something gearbox-0.4 needs failed to build",
        ),
        (
            format!("error: Cannot build '{GEARBOX}'.\n       Reason: 2 dependencies failed."),
            blocked(&[GEARBOX]),
            "something gearbox-0.4 needs failed to build",
        ),
        (
            format!("error: build of '{SPROCKET}^*', '{GEARBOX}' failed"),
            blocked(&[&format!("{SPROCKET}^*"), GEARBOX]),
            "something gearbox-0.4 needs failed to build",
        ),
        (
            "error: unable to download 'https://cache.example.org/nar/1.nar': HTTP error 502"
                .into(),
            Fault::Other,
            "unable to download 'https://cache.example.org/nar/1.nar': HTTP error 502",
        ),
    ];

    for (text, fault, title) in cases {
        let error = NixError::parse(&text);
        assert_eq!(error.fault, fault, "{text}");
        assert_eq!(error.title(), title, "{text}");
    }
}

#[test]
fn a_real_failure_repeats_its_builder_and_nothing_of_it_is_the_message() {
    let text = FAILING
        .lines()
        .filter_map(|line| match Line::parse(line) {
            Line::Nix(Event::Msg(msg)) if msg.text.contains("Cannot build") => {
                Some(msg.text.into_owned())
            }
            _ => None,
        })
        .next()
        .unwrap();
    let error = NixError::parse(&text);

    assert_eq!(error.quotes().count(), 25);
    assert_eq!(
        error.quotes().next_back(),
        Some("fatal: something went wrong")
    );
    assert_eq!(error.parts(Part::Message).count(), 0);
}

#[test]
fn an_evaluation_error_is_its_innermost_one_with_its_position() {
    let error = NixError::parse(
        "error:\n       … while calling the 'head' builtin\n         at /nix/store/00000000000000000000000000000004-source/lib/attrsets.nix:1696:13:\n         1695|           if length values == 1 || pred here (elemAt values 1) (head values) then\n         1696|             head values\n             |             ^\n         1697|           else\n\n       (stack trace truncated; use '--show-trace' to show the full, detailed trace)\n\n       error: attribute 'sproket' missing\n       at /nix/store/00000000000000000000000000000005-source/hosts/harbor.nix:12:5:\n           11|   environment.systemPackages = [\n           12|     pkgs.sproket\n             |     ^\n           13|   ];\n       Did you mean sprocket?",
    );

    assert_eq!(error.headline, "attribute 'sproket' missing");
    assert_eq!(error.fault, Fault::Other);
    assert_eq!(
        error.parts(Part::Position).collect::<Vec<_>>(),
        [
            "at /nix/store/00000000000000000000000000000005-source/hosts/harbor.nix:12:5:",
            "    11|   environment.systemPackages = [",
            "    12|     pkgs.sproket",
            "      |     ^",
            "    13|   ];",
        ]
    );
    assert_eq!(
        error.parts(Part::Message).collect::<Vec<_>>(),
        ["Did you mean sprocket?"]
    );
    assert_eq!(error.parts(Part::Trace).count(), 8);
}

#[test]
fn an_older_nix_puts_the_trace_after_the_error() {
    let error = NixError::parse(
        "error: undefined variable 'pkg'\n\n       at /etc/nixos/configuration.nix:3:7:\n\n            2|   x = [\n            3|     pkg\n             |     ^\n\n       … while evaluating the attribute 'x'\n\n       at /etc/nixos/configuration.nix:2:3:",
    );

    assert_eq!(error.headline, "undefined variable 'pkg'");
    assert_eq!(error.parts(Part::Position).count(), 4);
    assert_eq!(error.parts(Part::Trace).count(), 2);
}

#[test]
fn a_message_that_starts_below_its_error_is_read_from_there() {
    let error = NixError::parse(
        "error:\n       … while evaluating the option `system.build.toplevel':\n\n       error:\n       Failed assertions:\n       - services.harbor needs a domain\n       - services.quay needs a port",
    );
    assert_eq!(
        error.title(),
        "Failed assertions: services.harbor needs a domain"
    );
}

#[test]
fn a_build_that_fails_while_evaluating_is_found_below_the_trace() {
    let error = NixError::parse(&format!(
        "error:\n       … while importing a derivation\n\n       error: builder for '{SPROCKET}' failed with exit code 3;\n              last 1 log lines:\n              > error: no input\n              For full logs, run 'nix log {SPROCKET}'."
    ));
    assert_eq!(error.fault, build(Some(3), None));
    assert_eq!(error.quotes().collect::<Vec<_>>(), ["error: no input"]);
}

#[test]
fn an_empty_message_says_nothing_and_does_not_panic() {
    for text in ["", "\n\n", "error:", "error:\n"] {
        assert_eq!(NixError::parse(text).title(), "", "{text:?}");
    }
}

#[test]
fn names_a_derivation_by_its_path() {
    let cases = [
        (SPROCKET, "sprocket-1.2"),
        (
            "/nix/store/00000000000000000000000000000002-gearbox-0.4.drv^*",
            "gearbox-0.4",
        ),
        ("sprocket-1.2.drv", "sprocket-1.2"),
        ("sprocket-1.2", "sprocket-1.2"),
    ];
    for (path, name) in cases {
        assert_eq!(drv_name(path), name, "{path}");
    }
}

#[test]
fn a_line_tells_more_the_more_it_reads_like_the_reason() {
    let cases = [
        ("src/main.c:3:1: error: expected ';'", Telling::Error),
        ("error[E0432]: unresolved import `gear`", Telling::Error),
        (
            "ModuleNotFoundError: No module named 'gear'",
            Telling::Error,
        ),
        (
            "fatal error: gear.h: No such file or directory",
            Telling::Error,
        ),
        ("thread 'main' panicked at src/lib.rs:4:9:", Telling::Error),
        (
            "No package metadata was found for sprocket",
            Telling::Complaint,
        ),
        (
            "Could not find a configuration file for GEAR",
            Telling::Complaint,
        ),
        ("3 passed, 1 failed", Telling::Complaint),
        ("make: *** [Makefile:12: all] Error 2", Telling::Aftermath),
        (
            "error: could not compile `gear` (lib) due to 1 previous error",
            Telling::Aftermath,
        ),
        ("test result: ok. 45 passed; 0 failed", Telling::Nothing),
        ("Running phase: installPhase", Telling::Nothing),
        ("", Telling::Nothing),
    ];
    for (line, telling) in cases {
        assert_eq!(Telling::of(line), telling, "{line}");
    }
}
