use super::strict::UNKNOWN;
use crate::dossier::turn_receipts::effect::{Effect, ShipKind, effect};
use crate::dossier::turn_receipts::steps::{Join, Step, steps};
use crate::dossier::turn_receipts::{Call, said_by_output};

fn commit_args(args: &[String]) -> bool {
    let mut words = args.iter();
    while let Some(word) = words.next() {
        let takes_value = match word.as_str() {
            "--amend" | "--no-edit" | "--allow-empty" | "--no-verify" | "--signoff" | "--all"
            | "--quiet" => false,
            "--message" | "--file" => true,
            arg if arg.starts_with("--message=") || arg.starts_with("--file=") => false,
            arg if arg.starts_with('-') => {
                let flags = &arg[1..];
                let takes_value = flags.ends_with(['m', 'F']);
                let end = flags.len() - usize::from(takes_value);
                if !flags[..end].chars().all(|ch| "aqsnv".contains(ch)) {
                    return false;
                }
                takes_value
            }
            _ => return false,
        };
        if takes_value && words.next().is_none() {
            return false;
        }
    }
    true
}

fn push_arg(arg: &str) -> bool {
    match arg {
        "--force" | "--force-with-lease" | "--set-upstream" | "--follow-tags" | "--no-verify"
        | "--atomic" | "--quiet" | "--verbose" => true,
        _ if arg.starts_with('-') => arg[1..].chars().all(|ch| "fquv".contains(ch)),
        _ => !arg.starts_with('_'),
    }
}

fn git_step(step: &Step) -> bool {
    let [exe, args @ ..] = &step.words[..] else {
        return false;
    };
    if exe == "cd" {
        return args.len() == 1;
    }
    if exe != "git" {
        return false;
    }
    let args = match args {
        [flag, _, rest @ ..] if flag == "-C" => rest,
        rest => rest,
    };
    let [sub, rest @ ..] = args else {
        return false;
    };
    match sub.as_str() {
        "commit" => commit_args(rest),
        "push" => rest.iter().all(|arg| push_arg(arg)),
        "add" | "status" | "show" | "log" | "rev-parse" => true,
        _ => false,
    }
}

fn direct(command: &str, kind: ShipKind) -> bool {
    if command.contains(['#', '$', '\\', '`', '<', '>', '{', '}', '*', '?', '[']) {
        return false;
    }
    let Some(parsed) = steps(command) else {
        return false;
    };
    let mut parts = command.split("&&");
    for step in &parsed {
        let start = parts.next().and_then(|part| part.split_whitespace().next());
        if !matches!(start, Some("git" | "cd"))
            || step.is_tested
            || step.is_substituted
            || step.is_in_a_subshell
            || !matches!(step.join, None | Some(Join::And))
            || !git_step(step)
        {
            return false;
        }
    }
    parts.next().is_none()
        && parsed
            .iter()
            .filter(|step| effect(step).ship_kind == Some(kind))
            .count()
            == 1
}

fn observed(call: &Call, kind: ShipKind) -> Option<bool> {
    let command = call.command.as_deref()?;
    let result = call.result.as_ref()?;
    if call.hides_its_exit_code
        || result.text.starts_with("Command running in background")
        || result
            .text
            .starts_with("The user doesn't want to proceed with this tool use")
        || !direct(command, kind)
    {
        return None;
    }
    match said_by_output(kind, &result.text) {
        Some(false) => Some(false),
        _ if result.is_error => None,
        None if kind == ShipKind::Push => None,
        _ => Some(true),
    }
}

pub(super) fn made_the_move_it_shows(call: &Call, kind: ShipKind) -> bool {
    observed(call, kind) == Some(true)
}

pub(super) fn checked_effect(call: &Call, step: &Step) -> Effect {
    let known = effect(step);
    if let Some(kind @ (ShipKind::Commit | ShipKind::Push)) = known.ship_kind
        && observed(call, kind).is_none()
    {
        return UNKNOWN;
    }
    known
}
