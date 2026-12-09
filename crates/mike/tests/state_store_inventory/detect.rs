use std::collections::BTreeSet;
use std::sync::LazyLock;

use regex::Regex;

use super::cfg::item_end;
use super::tree::SourceFile;

static STATIC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?static\s+(?:mut\s+)?([A-Za-z_]\w*)\s*:(.*)$")
        .expect("static regex")
});
static STORE_TYPE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b(?:LazyLock|OnceLock|OnceCell|DashMap|DashSet|Mutex|RwLock)\b")
        .expect("store type regex")
});
static DASH: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bDash(?:Map|Set)\b").expect("dash regex"));
static STRUCT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?struct\s+([A-Za-z_]\w*)").expect("struct regex")
});
static FIELD: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*(?:pub(?:\([^)]*\))?\s+)?([a-z_]\w*)\s*:\s*(.*)$").expect("field regex")
});
static IMPL_FOR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bfor\s+(?:[A-Za-z_]\w*::)*([A-Za-z_]\w*)").expect("impl for"));
static IMPL_START: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*impl\b").expect("impl start"));
static IMPL_SELF: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^\s*impl\s*(?:<[^{]*?>)?\s*(?:[A-Za-z_]\w*::)*([A-Za-z_]\w*)").expect("impl")
});

#[derive(Clone)]
pub struct Found {
    pub file: String,
    pub line: usize,
    pub name: String,
    pub ty: String,
}

#[derive(Default)]
pub struct Decls {
    pub detected: Vec<Found>,
    pub names: BTreeSet<(String, String)>,
    pub impls: Vec<(String, String, usize, usize)>,
}

pub fn declarations(files: &[SourceFile]) -> Decls {
    let mut decls = Decls::default();
    for file in files {
        statics(file, &mut decls);
        structs(file, &mut decls);
        impls(file, &mut decls);
    }
    decls
}

fn statics(file: &SourceFile, decls: &mut Decls) {
    for (at, line) in file.code.iter().enumerate() {
        let Some(found) = STATIC.captures(line).filter(|_| file.shipped(at)) else {
            continue;
        };
        let name = found[1].to_owned();
        let mut ty = found[2].to_owned();
        let mut next = at;
        while !ty.contains('=') && next + 1 < file.code.len() {
            next += 1;
            ty.push(' ');
            ty.push_str(file.code[next].trim());
        }
        let ty = ty.split('=').next().unwrap_or_default().trim().to_owned();
        decls.names.insert((file.rel.clone(), name.clone()));
        if STORE_TYPE.is_match(&ty) {
            decls.detected.push(Found {
                file: file.rel.clone(),
                line: at + 1,
                name,
                ty,
            });
        }
    }
}

fn structs(file: &SourceFile, decls: &mut Decls) {
    for (at, line) in file.code.iter().enumerate() {
        let Some(found) = STRUCT.captures(line).filter(|_| file.shipped(at)) else {
            continue;
        };
        let name = found[1].to_owned();
        decls.names.insert((file.rel.clone(), name.clone()));
        let tail = &line[found.get(0).map_or(0, |m| m.end())..];
        let opener = tail
            .find(['{', '(', ';'])
            .map(|index| tail[index..].chars().next().unwrap_or(';'));
        match opener {
            Some('(') => tuple_fields(file, at, &name, decls),
            Some(';') => {}
            _ => braced_fields(file, at, &name, decls),
        }
    }
}

fn braced_fields(file: &SourceFile, start: usize, name: &str, decls: &mut Decls) {
    let end = item_end(&file.code, start);
    let mut depth = 0i32;
    for at in start..=end {
        if depth == 1
            && file.shipped(at)
            && let Some(found) = FIELD.captures(&file.code[at])
        {
            let ty = joined_type(&file.code, at, &found[2]);
            field(file, at, format!("{name}.{}", &found[1]), ty, decls);
        }
        depth += brace_delta(&file.code[at]);
    }
}

fn tuple_fields(file: &SourceFile, start: usize, name: &str, decls: &mut Decls) {
    let end = item_end(&file.code, start);
    let text: Vec<&str> = file.code[start..=end].iter().map(String::as_str).collect();
    let text = text.join(" ");
    let Some(open) = text.find('(') else {
        return;
    };
    let mut depth = 0i32;
    let mut parts = vec![String::new()];
    for c in text[open + 1..].chars() {
        match c {
            '(' | '<' | '[' => depth += 1,
            ')' if depth == 0 => break,
            ')' | '>' | ']' => depth -= 1,
            ',' if depth == 0 => {
                parts.push(String::new());
                continue;
            }
            _ => {}
        }
        if let Some(part) = parts.last_mut() {
            part.push(c);
        }
    }
    for (index, ty) in parts.into_iter().enumerate() {
        field(
            file,
            start,
            format!("{name}.{index}"),
            ty.trim().to_owned(),
            decls,
        );
    }
}

fn field(file: &SourceFile, at: usize, name: String, ty: String, decls: &mut Decls) {
    decls.names.insert((file.rel.clone(), name.clone()));
    if DASH.is_match(&ty) {
        decls.detected.push(Found {
            file: file.rel.clone(),
            line: at + 1,
            name,
            ty,
        });
    }
}

fn joined_type(code: &[String], at: usize, first: &str) -> String {
    let mut ty = first.trim().to_owned();
    let mut next = at;
    while angle_balance(&ty) > 0 && next + 1 < code.len() {
        next += 1;
        ty.push(' ');
        ty.push_str(code[next].trim());
    }
    ty.trim_end_matches(',').to_owned()
}

fn angle_balance(text: &str) -> i32 {
    let text = text.replace("->", "");
    text.matches('<').count() as i32 - text.matches('>').count() as i32
}

pub fn brace_delta(line: &str) -> i32 {
    line.matches('{').count() as i32 - line.matches('}').count() as i32
}

fn impls(file: &SourceFile, decls: &mut Decls) {
    for (at, line) in file.code.iter().enumerate() {
        if !IMPL_START.is_match(line) || !file.shipped(at) {
            continue;
        }
        let end = item_end(&file.code, at);
        let header: Vec<&str> = file.code[at..=end.min(at + 3)]
            .iter()
            .map(String::as_str)
            .collect();
        let header = header.join(" ");
        let header = header.split('{').next().unwrap_or_default();
        let ty = IMPL_FOR
            .captures(header)
            .or_else(|| IMPL_SELF.captures(header))
            .map(|found| found[1].to_owned());
        if let Some(ty) = ty {
            decls.impls.push((file.rel.clone(), ty, at, end));
        }
    }
}
