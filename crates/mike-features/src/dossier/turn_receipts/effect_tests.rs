use super::{Effect, May, ShipKind, effect, tool_effect};
use crate::dossier::turn_receipts::steps::steps;

fn of(command: &str) -> Effect {
    steps(command)
        .and_then(|steps| steps.first().map(effect))
        .unwrap_or(super::UNKNOWN)
}

#[test]
fn effect_of_a_known_check_is_a_check_and_ships_nothing() {
    for (command, kind) in [
        ("cargo nextest run -p mike", "test"),
        ("bash scripts/gate --full", "gate"),
        ("pnpm exec eslint .", "lint"),
    ] {
        let found = of(command);
        assert_eq!((found.check, found.ship), (May::Yes, May::No), "{command}");
        assert_eq!(found.check_kind, Some(kind), "{command}");
    }
}

#[test]
fn effect_of_a_command_that_ships_names_what_it_ships() {
    for (command, kind) in [
        ("git -C /x -c a.b=c commit -qm msg", ShipKind::Commit),
        ("git push origin main", ShipKind::Push),
        ("gh pr create --fill", ShipKind::PullRequest),
        ("glab mr merge 12", ShipKind::Merge),
        ("gh release create v1", ShipKind::Release),
        ("./scripts/deploy-everywhere abc", ShipKind::Deploy),
        ("kubectl rollout restart deploy/x", ShipKind::Deploy),
    ] {
        assert_eq!(of(command).ship_kind, Some(kind), "{command}");
        assert_eq!(of(command).ship, May::Yes, "{command}");
    }
}

#[test]
fn effect_of_reading_is_neither_a_check_nor_a_shipment() {
    for command in [
        "rg 'cargo test' src",
        "git log --oneline",
        "sed -n 1,20p a.rs",
        "gh pr view 3",
        "find . -name x",
    ] {
        let found = of(command);
        assert_eq!((found.check, found.ship), (May::No, May::No), "{command}");
    }
}

#[test]
fn effect_of_an_unknown_program_is_unsure_on_both() {
    for command in ["ssh mac 'git push'", "python3 run.py", "find . -exec x"] {
        let found = of(command);
        assert_eq!(
            (found.check, found.ship),
            (May::Unsure, May::Unsure),
            "{command}"
        );
    }
}

#[test]
fn a_dry_run_ships_nothing() {
    assert_eq!(of("git push --dry-run").ship, May::No);
    assert_eq!(of("scripts/deploy-infra --status").ship, May::No);
}

#[test]
fn tool_effect_tells_writing_from_running_and_from_looking() {
    let effects = |name: &str, path: Option<&str>| {
        let found = tool_effect(name, path);
        (found.check, found.ship)
    };
    assert_eq!(effects("Edit", None), (May::No, May::No));
    assert_eq!(effects("Read", Some("/a/b.rs")), (May::No, May::No));
    assert_eq!(effects("Read", Some("/a/b.PNG")), (May::Unsure, May::No));
    assert_eq!(effects("mcp__tether__send_mail", None), (May::No, May::No));
    assert_eq!(effects("Agent", None), (May::Unsure, May::Unsure));
}

#[test]
fn effect_of_a_reader_that_is_told_to_run_a_program_is_unknown() {
    for command in [
        "find . -name x -exec ./ship.sh {} +",
        "find . \"-exec\" ./ship.sh {} +",
        "find . -ok ./ship.sh {} +",
        "git grep -O./ship.sh needle",
        "git grep '-O./ship.sh' needle",
        "rg \"--pre=./ship.sh\" needle",
        "rg --pre ./ship.sh needle",
        "sort '--compress-program=./ship.sh' x",
    ] {
        assert_eq!(of(command), super::UNKNOWN, "{command}");
    }
    for command in [
        "find . -name x",
        "git log '--pretty=%h' -O",
        "rg --pretty '-- a'",
        "git push \"--dry-run\"",
    ] {
        assert_ne!(of(command), super::UNKNOWN, "{command}");
    }
    assert_eq!(of("git push \"--dry-run\"").ship, May::Unsure);
}
