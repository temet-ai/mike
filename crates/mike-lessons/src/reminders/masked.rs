const MASK: &str = "***";
const SECRET_NAMES: [&str; 8] = [
    "token", "secret", "password", "passwd", "pgpass", "apikey", "api_key", "api-key",
];
const SECRET_STARTS: [&str; 6] = ["sk-", "ghp_", "gho_", "github_pat_", "xox", "AKIA"];
const KEY_BYTES: usize = 16;
const SCHEMES: [&str; 3] = ["bearer", "basic", "token"];

pub fn masked(text: &str) -> String {
    let mut follows_secret_name = false;
    let mut words = Vec::new();
    for word in text.split_whitespace() {
        let bare = word.trim_matches(['"', '\'']);
        let scheme = SCHEMES
            .iter()
            .any(|scheme| bare.eq_ignore_ascii_case(scheme));
        if follows_secret_name && !scheme {
            words.push(MASK.to_owned());
            follows_secret_name = false;
            continue;
        }
        follows_secret_name = (follows_secret_name && scheme) || announces_secret(bare);
        words.push(masked_word(word));
    }
    words.join(" ")
}

fn names_secret(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    name.ends_with("authorization") || SECRET_NAMES.iter().any(|secret| name.contains(secret))
}

fn announces_secret(word: &str) -> bool {
    let is_flag = word.starts_with("--") && !word.contains('=');
    let is_header = word.ends_with(':');
    (is_flag || is_header) && names_secret(word.trim_end_matches(':'))
        || word.eq_ignore_ascii_case("bearer")
}

fn masked_word(word: &str) -> String {
    let bare = word.trim_start_matches(['"', '\'']);
    if bare.len() >= KEY_BYTES && SECRET_STARTS.iter().any(|start| bare.starts_with(start)) {
        return MASK.to_owned();
    }
    if let Some((name, _)) = word.split_once('=')
        && names_secret(name)
    {
        return format!("{name}={MASK}");
    }
    if let Some((scheme, rest)) = word.split_once("://")
        && let Some((login, host)) = rest.split_once('@')
        && login.contains(':')
        && !login.contains('/')
    {
        return format!("{scheme}://{MASK}@{host}");
    }
    word.to_owned()
}

#[cfg(test)]
#[path = "masked_tests.rs"]
mod tests;
