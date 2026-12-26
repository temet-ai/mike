const PREFIX: &str = "/codex";
const CLIENT_SEGMENTS: [&str; 2] = ["pid", "launch"];

fn after_prefix(path_and_query: &str) -> &str {
    path_and_query
        .strip_prefix(PREFIX)
        .unwrap_or(path_and_query)
}

fn after_client(rest: &str) -> Option<&str> {
    let (name, tail) = rest.strip_prefix('/')?.split_once('/')?;
    let end = tail.find(['/', '?']).unwrap_or(tail.len());
    CLIENT_SEGMENTS.contains(&name).then(|| &tail[end..])
}

pub(super) fn upstream(path_and_query: &str) -> &str {
    let rest = after_prefix(path_and_query);
    after_client(rest).unwrap_or(rest)
}

pub(super) fn names_client(path_and_query: &str) -> bool {
    after_client(after_prefix(path_and_query)).is_some()
}

pub(super) fn with_pid(path_and_query: &str, pid: i32) -> Option<String> {
    let rest = after_prefix(path_and_query);
    rest.starts_with('/')
        .then(|| format!("{PREFIX}/pid/{pid}{rest}"))
}

#[cfg(test)]
#[path = "path_tests.rs"]
mod path_tests;
