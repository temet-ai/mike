use mike_base::session_state::client_model;

const LONGEST_NAME: usize = 128;

pub(crate) fn model(session: &str) -> Option<String> {
    exact(&client_model::serving(session)?)
}

pub(crate) fn exact(name: &str) -> Option<String> {
    let name = name.trim().to_ascii_lowercase();
    let marked = name
        .strip_suffix(']')
        .and_then(|name| name.rsplit_once('['));
    let name = marked.map_or(name.as_str(), |(model, _)| model);
    let is_plain = name.len() <= LONGEST_NAME
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"-._:/@".contains(&byte));
    let has_version = name.bytes().any(|byte| byte.is_ascii_digit());
    let is_alias = name.ends_with("latest") || name.starts_with("arn:");
    (is_plain && has_version && !is_alias).then(|| name.to_owned())
}

pub(crate) fn of_client(session: &str, told: Option<&str>, after_a_tool: bool) -> Option<String> {
    match told {
        Some(told) => Some(told.to_owned()),
        None if after_a_tool => client_model::last(session),
        None => None,
    }
}

#[cfg(test)]
#[path = "recipient_tests.rs"]
mod tests;
