use bytes::Bytes;
use uuid::Uuid;

use crate::extract::headers::SESSION_ORIGIN_HEADER;
use crate::extract::request::entrypoint::client_facts;
use crate::extract::request::human_prompt::opening_prompt;
use crate::store::models::InterceptedRequest;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FirstSight {
    pub client: Option<String>,
    pub client_version: Option<String>,
    pub entrypoint: Option<String>,
    pub permission_mode: Option<String>,
    pub parent_hint: Option<Uuid>,
    pub request_body: Option<Bytes>,
    pub origin_header: Option<String>,
    pub first_prompt: Option<String>,
}

fn header<'a>(req: &'a InterceptedRequest, wanted: &str) -> Option<&'a str> {
    req.request_headers
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(wanted))
        .map(|(_, value)| value.as_str())
}

impl FirstSight {
    pub fn of_user_agent(user_agent: Option<&str>) -> Self {
        let facts = client_facts(user_agent, None);
        FirstSight {
            client: facts.client,
            client_version: facts.client_version,
            entrypoint: facts.entrypoint,
            ..FirstSight::default()
        }
    }

    pub fn of_request(req: &InterceptedRequest) -> Self {
        FirstSight {
            request_body: req.request_body.clone(),
            origin_header: header(req, SESSION_ORIGIN_HEADER).map(str::to_owned),
            ..Self::of_user_agent(header(req, "user-agent"))
        }
    }

    #[must_use]
    pub fn with_body_facts(&self) -> FirstSight {
        let Some(body) = self.request_body.as_deref() else {
            return self.clone();
        };
        let facts = client_facts(None, Some(body));
        FirstSight {
            client: self.client.clone().or(facts.client),
            client_version: self.client_version.clone().or(facts.client_version),
            entrypoint: self.entrypoint.clone().or(facts.entrypoint),
            permission_mode: self.permission_mode.clone(),
            parent_hint: self.parent_hint,
            request_body: None,
            origin_header: self.origin_header.clone(),
            first_prompt: opening_prompt(body),
        }
    }
}

pub const WRIGHT_PERMISSION_MODE: &str = "dontAsk";
const PERMISSION_MODE_FLAG: &str = "--permission-mode";

pub fn permission_mode_of_args(claude_args: &serde_json::Value) -> Option<String> {
    let args: Vec<&str> = claude_args
        .as_array()?
        .iter()
        .filter_map(serde_json::Value::as_str)
        .collect();
    args.iter().enumerate().find_map(|(at, arg)| {
        if let Some(value) = arg
            .strip_prefix(PERMISSION_MODE_FLAG)
            .and_then(|rest| rest.strip_prefix('='))
        {
            return (!value.is_empty()).then(|| value.to_owned());
        }
        (*arg == PERMISSION_MODE_FLAG)
            .then(|| args.get(at + 1).map(|value| (*value).to_owned()))
            .flatten()
    })
}

#[cfg(test)]
#[path = "identity_tests.rs"]
mod tests;
