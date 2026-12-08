use anyhow::Result;
use regex::Regex;

const SET_ENDS: [&str; 3] = [" where ", " from ", " returning "];

const FILTER_ENDS: [&str; 18] = [
    " where ",
    " join ",
    " left ",
    " right ",
    " inner ",
    " full ",
    " cross ",
    " order by ",
    " group by ",
    " having ",
    " limit ",
    " offset ",
    " returning ",
    " union ",
    " except ",
    " intersect ",
    " window ",
    " on conflict ",
];

pub(crate) struct Sql {
    insert: Regex,
    update: Regex,
    machines: Regex,
    ident: Regex,
}

pub(crate) fn normalise(sql: &str) -> String {
    sql.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

impl Sql {
    pub(crate) fn new() -> Result<Self> {
        Ok(Self {
            insert: Regex::new(r"\binsert into sessions\.sessions\b")?,
            update: Regex::new(
                r"\bupdate (?:only )?sessions\.sessions\b(?: (?:as )?[a-z_][a-z0-9_]*)? set ",
            )?,
            machines: Regex::new(
                r"\b(?:from|join) projects\.machines\b(?: (?:as )?[a-z_][a-z0-9_]*)? (?:where|on) ",
            )?,
            ident: Regex::new(r"[a-z_][a-z0-9_]*(?:\.[a-z_][a-z0-9_]*)*")?,
        })
    }

    pub(crate) fn inserts_session(&self, sql: &str) -> bool {
        self.insert.is_match(sql)
    }

    pub(crate) fn updated_session_columns(&self, sql: &str) -> Vec<String> {
        self.update
            .find_iter(sql)
            .flat_map(|m| assigned_columns(clause(&sql[m.end()..], &SET_ENDS)))
            .collect()
    }

    pub(crate) fn looks_up_machine_by_name(&self, sql: &str) -> bool {
        self.machines
            .find_iter(sql)
            .any(|m| self.names_machine(clause(&sql[m.end()..], &FILTER_ENDS)))
    }

    fn names_machine(&self, filter: &str) -> bool {
        self.ident.find_iter(filter).any(|m| {
            let last = m.as_str().rsplit('.').next().unwrap_or_default();
            last == "name" || last == "host_name"
        })
    }
}

fn clause<'a>(rest: &'a str, ends: &[&str]) -> &'a str {
    let mut depth = 0_i32;
    for (index, ch) in rest.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ';' => return &rest[..index],
            _ => {}
        }
        if depth < 0 {
            return &rest[..index];
        }
        if depth == 0 && ends.iter().any(|end| rest[index..].starts_with(end)) {
            return &rest[..index];
        }
    }
    rest
}

fn split_top(text: &str) -> Vec<&str> {
    let mut parts = Vec::new();
    let mut depth = 0_i32;
    let mut start = 0;
    for (index, ch) in text.char_indices() {
        match ch {
            '(' => depth += 1,
            ')' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(&text[start..index]);
                start = index + 1;
            }
            _ => {}
        }
    }
    parts.push(&text[start..]);
    parts
}

fn assigned_columns(set_list: &str) -> Vec<String> {
    split_top(set_list)
        .into_iter()
        .filter_map(|assignment| assignment.split('=').next())
        .flat_map(|target| {
            target
                .trim()
                .trim_start_matches('(')
                .trim_end_matches(')')
                .split(',')
                .map(column_name)
                .collect::<Vec<_>>()
        })
        .collect()
}

fn column_name(target: &str) -> String {
    let bare = target.trim().replace('"', "");
    bare.rsplit('.').next().unwrap_or_default().to_owned()
}
