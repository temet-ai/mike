use super::effect::{passes_through, program_name};
use super::steps::{Join, Step};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Options {
    pub pipefail: bool,
    pub errexit: bool,
}

impl Options {
    pub fn at(steps: &[Step], at: usize) -> Self {
        steps[..at]
            .iter()
            .filter(|step| !step.is_substituted && !step.is_in_a_subshell)
            .fold(Self::default(), Self::after)
    }

    fn after(mut self, step: &Step) -> Self {
        match program_name(&step.words) {
            "set" => self.set(&step.words[1..]),
            "setopt" => step.words[1..]
                .iter()
                .for_each(|name| self.name(name, true)),
            "unsetopt" => step.words[1..]
                .iter()
                .for_each(|name| self.name(name, false)),
            _ => {}
        }
        self
    }

    fn set(&mut self, words: &[String]) {
        let mut rest = words.iter();
        while let Some(word) = rest.next() {
            let on = word.starts_with('-');
            if !on && !word.starts_with('+') {
                continue;
            }
            if word.contains('e') {
                self.errexit = on;
            }
            if word.ends_with('o')
                && let Some(name) = rest.next()
            {
                self.name(name, on);
            }
        }
    }

    fn name(&mut self, name: &str, on: bool) {
        match name.replace('_', "").to_ascii_lowercase().as_str() {
            "pipefail" => self.pipefail = on,
            "errexit" => self.errexit = on,
            _ => {}
        }
    }
}

fn is_joined_to_the_next(step: &Step) -> bool {
    matches!(step.join, Some(Join::And | Join::Or | Join::Pipe))
}

fn start_of_its_list(steps: &[Step], at: usize) -> usize {
    steps[..at]
        .iter()
        .rposition(|step| !is_joined_to_the_next(step))
        .map_or(0, |last_of_another| last_of_another + 1)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LedTo {
    Always,
    OnlyWhenAllWentWell,
    Sometimes,
}

pub fn led_to(steps: &[Step], at: usize) -> LedTo {
    let before = &steps[start_of_its_list(steps, at)..at];
    let joined_by = |join: Join| move |step: &&Step| step.join == Some(join);
    if before.iter().any(|step| joined_by(Join::Or)(&step)) {
        return LedTo::Sometimes;
    }
    if before
        .iter()
        .filter(joined_by(Join::And))
        .all(passes_through)
    {
        LedTo::Always
    } else {
        LedTo::OnlyWhenAllWentWell
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Place<'a> {
    before: &'a [Step],
    from_here: &'a [Step],
    is_last_list: bool,
    options: Options,
    step: &'a Step,
}

impl<'a> Place<'a> {
    pub fn of(steps: &'a [Step], at: usize) -> Self {
        let first = start_of_its_list(steps, at);
        let last = steps[at..]
            .iter()
            .position(|step| !is_joined_to_the_next(step))
            .map_or(steps.len() - 1, |here| at + here);
        Self {
            before: &steps[first..at],
            from_here: &steps[at..last],
            is_last_list: last + 1 == steps.len(),
            options: Options::at(steps, at),
            step: &steps[at],
        }
    }

    fn its_status_is_read(&self) -> bool {
        !(self.step.is_tested || self.step.is_substituted)
    }

    fn holds(&self, step: &Step) -> bool {
        match step.join {
            Some(Join::And) => self.is_last_list,
            Some(Join::Pipe) => self.options.pipefail,
            _ => false,
        }
    }

    pub fn success_is_its_own(&self) -> bool {
        let was_reached = self.before.iter().all(|step| match step.join {
            Some(Join::And) => self.is_last_list,
            Some(Join::Pipe) => true,
            _ => false,
        });
        self.its_status_is_read()
            && was_reached
            && self.from_here.iter().all(|step| self.holds(step))
            && (self.is_last_list || self.options.errexit)
    }

    pub fn success_ran_it(&self) -> bool {
        let is_kept = |step: &Step| matches!(step.join, Some(Join::And | Join::Pipe));
        self.is_last_list && self.before.iter().all(is_kept) && self.from_here.iter().all(is_kept)
    }

    pub fn failure_is_its_own(&self) -> bool {
        self.its_status_is_read()
            && self.is_last_list
            && self.from_here.is_empty()
            && !self.options.errexit
    }
}

fn may_have_ended_it(step: &Step, succeeded: bool) -> bool {
    let is_an_exit = matches!(program_name(&step.words), "exit" | "return" | "exec");
    let code = step.words.get(1).and_then(|code| code.parse::<u32>().ok());
    is_an_exit && !(succeeded && code.is_some_and(|code| code > 0))
}

pub fn was_not_ended_before(steps: &[Step], succeeded: bool) -> bool {
    steps.iter().all(|step| !may_have_ended_it(step, succeeded))
}

pub fn was_reached(steps: &[Step], at: usize, is_error: bool) -> bool {
    let before = &steps[..at];
    let first = start_of_its_list(steps, at);
    let may_have_stopped = is_error && Options::at(steps, at).errexit;
    let let_it_run = |step: &Step| match step.join {
        Some(Join::Pipe) => true,
        Some(Join::And) => passes_through(step),
        _ => false,
    };
    was_not_ended_before(&before[..first], !is_error)
        && !(may_have_stopped && !before.iter().all(passes_through))
        && before[first..].iter().all(let_it_run)
}
