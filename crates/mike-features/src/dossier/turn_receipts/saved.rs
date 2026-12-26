use std::sync::LazyLock;

use regex::Regex;

use super::output::shows_the_end;
use super::pattern;
use super::status::{LedTo, Options, led_to};
use super::steps::{Join, Step, steps};

static STATUS: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"\$\?|\$\{PIPESTATUS\[0\]\}|\$\{pipestatus\[1\]\}|\$pipestatus\[1\]")
});
static PRINTS: LazyLock<Regex> = LazyLock::new(|| pattern(r"^echo\s+(.*)$"));
static EXITS: LazyLock<Regex> = LazyLock::new(|| pattern(r#"^exit\s+"?\{status\}"?$"#));
static KEEPS: LazyLock<Regex> =
    LazyLock::new(|| pattern(r#"^(?:local |export )?([A-Za-z_]\w*)="?\{status\}"?$"#));
const HERE: &str = "{status}";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Statement {
    from: usize,
    to: usize,
}

fn statements(command: &str) -> Option<Vec<Statement>> {
    let mut found = Vec::new();
    let mut quote: Option<char> = None;
    let mut from = 0;
    let mut chars = command.char_indices();
    while let Some((at, ch)) = chars.next() {
        match quote {
            Some('"') if ch == '\\' => {
                chars.next();
            }
            Some(open) if ch == open => quote = None,
            Some(_) => {}
            None => match ch {
                '\\' => {
                    chars.next();
                }
                '\'' | '"' => quote = Some(ch),
                ';' | '\n' | '&' | '|' | '(' | ')' => {
                    found.push(Statement { from, to: at });
                    from = at + ch.len_utf8();
                }
                _ => {}
            },
        }
    }
    found.push(Statement {
        from,
        to: command.len(),
    });
    quote.is_none().then_some(found)
}

fn is_literal_there(command: &str, at: usize) -> bool {
    let before = &command[..at];
    before.matches('\'').count() % 2 == 1
}

fn unquoted(argument: &str) -> Option<&str> {
    let argument = argument.trim();
    let inner = argument
        .strip_prefix('"')
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or(argument);
    let is_plain = !inner.contains(['"', '\'', '$', '`', '\\']) && !inner.starts_with('-');
    is_plain.then_some(inner)
}

fn printed(argument: &str, output: &str, is_last: bool) -> Option<bool> {
    let text = unquoted(argument)?;
    let (before, after) = text.split_once(HERE)?;
    if after.contains(HERE) {
        return None;
    }
    let says_what_it_is = text.chars().filter(|c| c.is_alphabetic()).count() > HERE.len();
    let line = Regex::new(&format!(
        r"(?m)^\s*{}(\d+){}\s*$",
        regex::escape(before),
        regex::escape(after)
    ))
    .ok()?;
    let codes: Vec<&str> = if says_what_it_is {
        line.captures_iter(output)
            .filter_map(|found| found.get(1))
            .map(|code| code.as_str())
            .collect()
    } else {
        let last = output.lines().rfind(|line| !line.trim().is_empty())?;
        let code = line.captures(last).and_then(|found| found.get(1))?;
        is_last.then_some(vec![code.as_str()])?
    };
    let first = codes.first()?;
    codes
        .iter()
        .all(|code| code == first)
        .then_some(*first == "0")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Reads {
    ThisCheck,
    MoreThanThisCheck,
}

fn what_it_reads(
    prior: &[Step],
    (steps, at): (&[Step], usize),
    is_of_the_first: bool,
) -> Option<Reads> {
    let last = prior.len().checked_sub(1).filter(|last| *last >= at)?;
    let is_one_pipeline = steps[at..last]
        .iter()
        .all(|step| step.join == Some(Join::Pipe));
    let starts_it = at == 0 || steps[at - 1].join != Some(Join::Pipe);
    let is_plain = !(steps[at].is_tested || steps[at].is_substituted);
    if !(is_plain && is_one_pipeline && steps[last].join == Some(Join::Then)) {
        return None;
    }
    let when_reached = match led_to(steps, at) {
        LedTo::Always => Reads::ThisCheck,
        LedTo::OnlyWhenAllWentWell => Reads::MoreThanThisCheck,
        LedTo::Sometimes => return None,
    };
    if is_of_the_first {
        return starts_it.then_some(when_reached);
    }
    if starts_it && last == at {
        return Some(when_reached);
    }
    let options = Options::at(steps, at);
    if !options.pipefail {
        return (last == at).then_some(when_reached);
    }
    let cannot_fail = starts_it && steps[at + 1..=last].iter().all(shows_the_end);
    Some(if cannot_fail {
        when_reached
    } else {
        Reads::MoreThanThisCheck
    })
}

pub fn says_it_passed(
    command: &str,
    (steps_run, at): (&[Step], usize),
    (output, ended_well): (&str, Option<bool>),
) -> Option<bool> {
    let mut read = STATUS.find_iter(command);
    let status = read.next().filter(|_| read.next().is_none())?;
    if is_literal_there(command, status.start()) {
        return None;
    }
    let all = statements(command)?;
    let holds = |one: &Statement| one.from <= status.start() && status.end() <= one.to;
    let place = all.iter().position(holds)?;
    let prior = steps(&command[..all[place].from])?;
    let reads = what_it_reads(&prior, (steps_run, at), status.as_str() != "$?")?;
    let text = |one: &Statement, name: &str| command[one.from..one.to].trim().replace(name, HERE);
    let is_last = |place: usize| {
        all[place + 1..]
            .iter()
            .all(|one| text(one, HERE).is_empty())
    };
    let settle = |place: usize, name: &str| {
        let statement = text(&all[place], name);
        if EXITS.is_match(&statement) {
            return ended_well.filter(|_| is_last(place));
        }
        printed(&PRINTS.captures(&statement)?[1], output, is_last(place))
    };
    let statement = text(&all[place], status.as_str());
    let can_say = |passed: &bool| *passed || reads == Reads::ThisCheck;
    let Some(kept) = KEEPS.captures(&statement) else {
        return settle(place, status.as_str()).filter(can_say);
    };
    let names = [format!("${{{}}}", &kept[1]), format!("${}", &kept[1])];
    let uses: Vec<Option<bool>> = (place + 1..all.len())
        .flat_map(|later| names.iter().map(move |name| (later, name)))
        .filter(|(later, name)| command[all[*later].from..all[*later].to].contains(name.as_str()))
        .map(|(later, name)| settle(later, name))
        .collect();
    let said: Vec<bool> = uses.into_iter().flatten().collect();
    let first = said.first()?;
    said.iter()
        .all(|one| one == first)
        .then_some(*first)
        .filter(can_say)
}

#[cfg(test)]
#[path = "saved_tests.rs"]
mod tests;
