use std::net::Ipv4Addr;
use std::sync::LazyLock;

use regex::Regex;

const REMOVED: &str = "[removed]";
const SHORTEST_KEY: usize = 16;

static CREDENTIAL_STORE: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r"(?i)(?:^|[\s/'=:])\.env(?:rc|\.\w+)?\b|\.netrc\b|\.pem\b|\.pgpass\b|\bid_(?:rsa|ed25519|ecdsa)\b|\bcredentials?\b|\bkeyring\b|\bprintenv\b|\bsecret-tool\b|\bpass (?:show|insert)\b|\bgh auth\b|\bgpg\b|(?:^|[;&|]\s*)env\s*(?:$|[|;&>])",
    )
});
static PRIVATE_KEY: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)-----(?:BEGIN|END) [A-Z0-9 -]*PRIVATE KEY"));
static NAMED_SECRET: LazyLock<Regex> = LazyLock::new(|| {
    pattern(
        r#"(?i)((?:--?[\w-]*(?:key|token|secret|password)[ =]|[\w-]*(?:api[_-]?key|access[_-]?key|token|secret|passwo?r?d|authorization|cookie)["']?\s*[:=]\s*)["']?)(?:bearer\s+|basic\s+)?[^\s"',;&]{6,}"#,
    )
});
static BEARER: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?i)\b(bearer|basic)\s+[\w.~+/=-]{8,}"));
static ACCOUNT_IN_URL: LazyLock<Regex> = LazyLock::new(|| pattern(r"://[^/\s@]+@"));
static EMAIL: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"[\w.+-]+@[A-Za-z0-9-]+(?:\.[A-Za-z0-9-]+)*\.[A-Za-z]{2,}\b"));
static HOME: LazyLock<Regex> =
    LazyLock::new(|| pattern(r"(?:/home/|/Users/|[A-Z]:\\Users\\)[\w.-]+"));
static KNOWN_KEY: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"\b(?:(?:sk|pk|rk)[-_]|ghp|gho|ghs|github_pat|glpat|xox[abprs]|AKIA|AIza)[-_\w]{8,}")
});
static RUN: LazyLock<Regex> = LazyLock::new(|| pattern(r"[A-Za-z0-9]{16,}"));
static UUID: LazyLock<Regex> = LazyLock::new(|| {
    pattern(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
});
static ADDRESS: LazyLock<Regex> = LazyLock::new(|| pattern(r"\b\d{1,3}(?:\.\d{1,3}){3}\b"));

fn pattern(source: &str) -> Regex {
    Regex::new(source).unwrap_or_else(|error| unreachable!("fixed pattern: {error}"))
}

fn is_key(run: &str) -> bool {
    run.len() >= SHORTEST_KEY
        && run.chars().any(|c| c.is_ascii_alphabetic())
        && run.chars().filter(char::is_ascii_digit).count() >= 2
}

fn is_reachable_address(text: &str) -> bool {
    text.parse::<Ipv4Addr>()
        .is_ok_and(|address| !address.is_loopback() && !address.is_unspecified())
}

pub fn holds_a_private_key(text: &str) -> bool {
    PRIVATE_KEY.is_match(text)
}

pub fn opens_a_credential_store(text: &str) -> bool {
    CREDENTIAL_STORE.is_match(text)
}

pub fn scrub(text: &str) -> String {
    if holds_a_private_key(text) {
        return REMOVED.to_owned();
    }
    let text = ACCOUNT_IN_URL.replace_all(text, format!("://{REMOVED}@"));
    let text = KNOWN_KEY.replace_all(&text, REMOVED);
    let text = BEARER.replace_all(&text, format!("$1 {REMOVED}"));
    let text = NAMED_SECRET.replace_all(&text, format!("${{1}}{REMOVED}"));
    let text = EMAIL.replace_all(&text, REMOVED);
    let text = HOME.replace_all(&text, "~");
    let text = UUID.replace_all(&text, REMOVED);
    let text = ADDRESS.replace_all(&text, |found: &regex::Captures<'_>| {
        if is_reachable_address(&found[0]) {
            REMOVED.to_owned()
        } else {
            found[0].to_owned()
        }
    });
    RUN.replace_all(&text, |found: &regex::Captures<'_>| {
        if is_key(&found[0]) {
            REMOVED.to_owned()
        } else {
            found[0].to_owned()
        }
    })
    .into_owned()
}

pub fn holds_a_private_detail(text: &str) -> bool {
    text.contains(REMOVED)
        || holds_a_private_key(text)
        || opens_a_credential_store(text)
        || scrub(text) != text
}

#[cfg(test)]
#[path = "private_text_tests.rs"]
mod tests;
