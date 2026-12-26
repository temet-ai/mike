use serde::Deserialize;
use serde_json::Value;

pub const CLAUDE_CODE_CLIENT: &str = "claude_code";
pub const CODEX_CLIENT: &str = "codex";
const CLAUDE_CLI_AGENT: &str = "claude-cli/";
const CODEX_TYPED_INTO: [&str; 5] = [
    "codex-tui",
    "codex_cli_rs",
    "codex_vscode",
    "codex_chatgpt_",
    "Codex Desktop",
];
const SCHEDULED_WORKLOAD: &str = "workload/cron";
const ENTRYPOINT: &str = "cc_entrypoint=";
const CC_VERSION: &str = "cc_version=";

#[derive(Deserialize)]
struct SystemOnly {
    #[serde(default)]
    system: Option<Value>,
}

pub fn system_texts(body: &Value) -> Vec<&str> {
    match body.get("system") {
        Some(Value::String(text)) => vec![text.as_str()],
        Some(Value::Array(blocks)) => blocks
            .iter()
            .filter_map(|b| b.get("text").and_then(Value::as_str))
            .collect(),
        _ => Vec::new(),
    }
}

fn token_after(text: &str, key: &str) -> Option<String> {
    let at = text.find(key)? + key.len();
    let value: String = text[at..]
        .chars()
        .take_while(|c| !matches!(c, ';' | ' ' | '\n' | '\r' | '\t' | '"'))
        .collect();
    (!value.is_empty()).then_some(value)
}

fn system_token(body: &Value, key: &str) -> Option<String> {
    system_texts(body)
        .into_iter()
        .find_map(|text| token_after(text, key))
}

pub fn entrypoint(body: &Value) -> Option<String> {
    system_token(body, ENTRYPOINT)
}

pub fn cc_version(body: &Value) -> Option<String> {
    system_token(body, CC_VERSION)
}

pub fn client_from_user_agent(ua: &str) -> Option<(String, String)> {
    let (client, rest) = match codex_agent(ua) {
        Some((_, rest)) => (CODEX_CLIENT, rest),
        None => (
            CLAUDE_CODE_CLIENT,
            ua.trim().strip_prefix(CLAUDE_CLI_AGENT)?,
        ),
    };
    let version: String = rest
        .chars()
        .take_while(|c| !c.is_whitespace() && *c != '(')
        .collect();
    (!version.is_empty()).then(|| (client.to_owned(), version))
}

fn codex_agent(ua: &str) -> Option<(&str, &str)> {
    ua.trim().split_once('/').filter(|(program, rest)| {
        program.to_ascii_lowercase().starts_with(CODEX_CLIENT) || embeds_codex(program, rest)
    })
}

fn embeds_codex(program: &str, rest: &str) -> bool {
    rest.strip_suffix(')')
        .and_then(|rest| rest.rsplit_once('('))
        .and_then(|(_, client)| client.split_once("; "))
        .is_some_and(|(name, _)| name == program)
}

fn agent_items(ua: &str) -> Option<impl Iterator<Item = &str>> {
    let rest = ua.trim().strip_prefix(CLAUDE_CLI_AGENT)?;
    let inside = rest.split_once('(')?.1.split_once(')')?.0;
    Some(inside.split(',').map(str::trim))
}

pub fn entrypoint_from_user_agent(ua: &str) -> Option<String> {
    if let Some((program, _)) = codex_agent(ua) {
        let typed_into = CODEX_TYPED_INTO
            .iter()
            .any(|surface| program.starts_with(surface));
        return Some(if typed_into {
            "cli".to_owned()
        } else {
            format!("sdk-{program}")
        });
    }
    let value = agent_items(ua)?.nth(1)?;
    (!value.is_empty()).then(|| value.to_owned())
}

pub fn is_scheduled_run(ua: &str) -> bool {
    agent_items(ua).is_some_and(|mut items| items.any(|item| item == SCHEDULED_WORKLOAD))
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ClientFacts {
    pub client: Option<String>,
    pub client_version: Option<String>,
    pub entrypoint: Option<String>,
}

pub fn system_of_bytes(body: &[u8]) -> Option<Value> {
    serde_json::from_slice::<SystemOnly>(body).ok()?.system
}

pub fn client_facts(user_agent: Option<&str>, body: Option<&[u8]>) -> ClientFacts {
    let system = body
        .and_then(system_of_bytes)
        .map(|system| serde_json::json!({ "system": system }));
    let entrypoint = user_agent
        .and_then(entrypoint_from_user_agent)
        .or_else(|| system.as_ref().and_then(entrypoint));
    let (client, client_version) = match user_agent.and_then(client_from_user_agent) {
        Some((client, version)) => (Some(client), Some(version)),
        None => {
            let version = system.as_ref().and_then(cc_version);
            (
                version.as_ref().map(|_| CLAUDE_CODE_CLIENT.to_owned()),
                version,
            )
        }
    };
    ClientFacts {
        client,
        client_version,
        entrypoint,
    }
}

#[cfg(test)]
#[path = "entrypoint_tests.rs"]
mod tests;
