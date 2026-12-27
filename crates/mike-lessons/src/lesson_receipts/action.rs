use crate::wire::shell_commands::simple_commands;

const PLACEHOLDER: &str = "\u{1}";
const SCRIPT_FOLDERS: [&str; 2] = ["scripts/", "bin/"];
const EVERYDAY: &[&[&str]] = &[
    &["cat"],
    &["cd"],
    &["claude"],
    &["curl"],
    &["gh", "issue", "list"],
    &["gh", "issue", "view"],
    &["gh", "pr", "checks"],
    &["gh", "pr", "diff"],
    &["gh", "pr", "list"],
    &["gh", "pr", "view"],
    &["gh", "run", "list"],
    &["gh", "run", "view"],
    &["git", "add"],
    &["git", "branch"],
    &["git", "diff"],
    &["git", "fetch"],
    &["git", "log"],
    &["git", "show"],
    &["git", "status"],
    &["grep"],
    &["ls"],
    &["pgrep"],
    &["ps"],
    &["rg"],
    &["set"],
    &["ssh"],
    &["systemctl", "is-active"],
    &["systemctl", "status"],
];
const EVERYDAY_WITHOUT_OPTIONS: &[&[&str]] = &[
    &["gh", "pr", "create"],
    &["git", "commit"],
    &["git", "push"],
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expected {
    pub name: String,
    pub value: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Command {
    pub words: Vec<String>,
    pub later: Vec<String>,
    pub options: Vec<Expected>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    Tool(String),
    Command(Command),
}

#[derive(Debug, Clone, Copy)]
pub struct Called<'a> {
    pub tool: &'a str,
    pub command: Option<&'a str>,
}

pub fn bare_tool(name: &str) -> &str {
    name.rsplit("__").next().unwrap_or(name)
}

fn is_tool_name(span: &str) -> bool {
    let bare = bare_tool(span);
    bare.contains('_')
        && bare
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
        && bare.starts_with(|c: char| c.is_ascii_lowercase())
}

fn without_placeholders(span: &str) -> String {
    let mut out = String::with_capacity(span.len());
    let mut depth = 0_u32;
    let mut chars = span.chars().peekable();
    while let Some(c) = chars.next() {
        match c {
            '<' if chars.peek().is_some_and(|next| next.is_alphabetic()) => {
                depth += 1;
                if depth == 1 {
                    out.push_str(PLACEHOLDER);
                }
            }
            '>' if depth > 0 => depth -= 1,
            _ if depth == 0 => out.push(c),
            _ => {}
        }
    }
    out
}

fn is_open(word: &str) -> bool {
    word.contains(PLACEHOLDER)
        || matches!(word, "..." | "…" | "-" | "--")
        || word.starts_with(['[', '$', '"'])
        || word.contains(['#', '{'])
        || (word.chars().any(|c| c.is_ascii_uppercase())
            && !word.chars().any(|c| c.is_ascii_lowercase()))
}

fn without_dot(word: &str) -> &str {
    word.strip_prefix("./").unwrap_or(word)
}

fn is_program(word: &str) -> bool {
    let name = without_dot(word).trim_start_matches("~/");
    !name.is_empty()
        && name.starts_with(|c: char| c.is_ascii_lowercase() || c == '/' || c == '.')
        && name
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "/._+-".contains(c))
        && (!name.contains('/') || SCRIPT_FOLDERS.iter().any(|folder| name.contains(folder)))
}

fn option(word: &str) -> Option<Expected> {
    if !word.starts_with('-') || matches!(word, "-" | "--") {
        return None;
    }
    let (name, value) = match word.split_once('=') {
        Some((name, value)) => (name, (!is_open(value)).then(|| value.to_owned())),
        None => (word, None),
    };
    Some(Expected {
        name: name.to_owned(),
        value,
    })
}

fn read(span: &str) -> Option<Command> {
    let parts = simple_commands(&without_placeholders(span));
    let mut command = Command::default();
    let mut leading = true;
    let mut takes_value = false;
    for word in parts.first()? {
        if let Some(option) = option(word) {
            command.options.push(option);
            leading = false;
            takes_value = !word.contains('=');
            continue;
        }
        if is_open(word) {
            leading = false;
        } else if let Some(option) = command.options.last_mut().filter(|_| takes_value) {
            option.value = Some(word.clone());
        } else if leading {
            command.words.push(without_dot(word).to_owned());
        } else {
            command.later.push(word.clone());
        }
        takes_value = false;
    }
    (!command.words.is_empty()).then_some(command)
}

fn starts_with(words: &[String], everyday: &[&[&str]]) -> bool {
    everyday.iter().any(|known| {
        words.len() >= known.len() && words.iter().zip(known.iter()).all(|(a, b)| a == b)
    })
}

impl Action {
    pub fn named_by(span: &str) -> Option<Self> {
        let span = span.trim();
        if is_tool_name(span) {
            return Some(Self::Tool(bare_tool(span).to_owned()));
        }
        let command = read(span)?;
        let words = &command.words;
        let program = words.first()?;
        let plain = command.options.is_empty() && command.later.is_empty();
        if !is_program(program)
            || (words.len() == 1 && plain && !program.contains('/'))
            || starts_with(words, EVERYDAY)
            || (plain && starts_with(words, EVERYDAY_WITHOUT_OPTIONS))
        {
            return None;
        }
        Some(Self::Command(command))
    }

    pub fn done_by(&self, call: &Called<'_>) -> bool {
        match self {
            Self::Tool(name) => bare_tool(call.tool) == name,
            Self::Command(wanted) => call.command.is_some_and(|given| {
                simple_commands(given)
                    .iter()
                    .any(|run| wanted.is_run_by(run))
            }),
        }
    }

    pub(super) fn done_without(&self, call: &Called<'_>, flags: &[&str]) -> bool {
        let Self::Command(wanted) = self else {
            return self.done_by(call);
        };
        call.command.is_some_and(|given| {
            simple_commands(given).iter().any(|run| {
                wanted.is_run_by(run) && !run.iter().any(|word| flags.contains(&word.as_str()))
            })
        })
    }

    pub fn needle(&self) -> &str {
        match self {
            Self::Tool(name) => name,
            Self::Command(command) => command
                .words
                .first()
                .map_or("", |word| word.trim_start_matches("~/")),
        }
    }

    pub fn phrase(&self) -> String {
        match self {
            Self::Tool(name) => name.clone(),
            Self::Command(command) => command.words.join(" "),
        }
    }

    pub fn label(&self) -> String {
        match self {
            Self::Tool(name) => name.clone(),
            Self::Command(command) => command.label(),
        }
    }
}

impl Command {
    fn label(&self) -> String {
        let mut label = self.words.join(" ");
        let options = self
            .options
            .iter()
            .flat_map(|option| std::iter::once(&option.name).chain(option.value.as_ref()));
        for word in self.later.iter().chain(options) {
            label.push(' ');
            label.push_str(word);
        }
        label
    }

    fn is_run_by(&self, run: &[String]) -> bool {
        let (Some((program, given)), Some((wanted, subcommands))) =
            (run.split_first(), self.words.split_first())
        else {
            return false;
        };
        if !is_the_program(program, wanted) {
            return false;
        }
        let mut plain = given.iter().filter(|word| !word.starts_with('-'));
        subcommands
            .iter()
            .all(|wanted| plain.next().is_some_and(|word| word == wanted))
            && self.later.iter().all(|word| given.contains(word))
            && self.options.iter().all(|option| has_option(given, option))
    }
}

fn is_the_program(word: &str, wanted: &str) -> bool {
    let word = without_dot(word);
    let wanted = wanted.trim_start_matches("~/");
    word == wanted
        || word
            .strip_suffix(wanted)
            .is_some_and(|folder| folder.ends_with('/'))
}

fn has_option(given: &[String], option: &Expected) -> bool {
    given.iter().enumerate().any(|(at, word)| {
        let (name, attached) = match word.split_once('=') {
            Some((name, value)) if name.starts_with('-') => (name, Some(value)),
            _ => (word.as_str(), None),
        };
        name == option.name
            && option.value.as_deref().is_none_or(|wanted| {
                attached.or_else(|| given.get(at + 1).map(String::as_str)) == Some(wanted)
            })
    })
}

#[cfg(test)]
#[path = "action_tests.rs"]
mod tests;
