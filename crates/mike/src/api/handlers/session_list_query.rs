use axum::extract::rejection::QueryRejection;
use axum::extract::{FromRequestParts, Query};
use axum::http::Uri;
use axum::http::request::Parts;

use super::ListParams;
use crate::session_state::Launcher;

const LAUNCHER: &str = "launcher=";

pub(crate) struct SessionListQuery(pub(crate) ListParams);

impl<S: Send + Sync> FromRequestParts<S> for SessionListQuery {
    type Rejection = QueryRejection;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        let joined = parts
            .uri
            .query()
            .and_then(|query| format!("/?{}", join_launchers(query)).parse::<Uri>().ok());
        let Query(params) = Query::try_from_uri(joined.as_ref().unwrap_or(&parts.uri))?;
        Ok(SessionListQuery(params))
    }
}

fn join_launchers(query: &str) -> String {
    let (launchers, mut pairs): (Vec<&str>, Vec<&str>) = query
        .split('&')
        .partition(|pair| pair.starts_with(LAUNCHER));
    let names: Vec<&str> = launchers
        .iter()
        .filter_map(|pair| pair.strip_prefix(LAUNCHER))
        .collect();
    let joined = format!("{LAUNCHER}{}", names.join(","));
    if !names.is_empty() {
        pairs.push(&joined);
    }
    pairs.join("&")
}

pub(crate) fn launchers_of(raw: Option<&str>) -> Result<Vec<String>, String> {
    raw.unwrap_or_default()
        .split(',')
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| match Launcher::parse(name) {
            Some(launcher) => Ok(launcher.as_str().to_owned()),
            None => Err(format!(
                "launcher: unknown launcher '{name}', expected one of {}",
                Launcher::ALL.map(Launcher::as_str).join(", ")
            )),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn join_launchers_repeated_parameter_becomes_one_list() {
        assert_eq!(
            join_launchers("limit=5&launcher=ask_kit&order=asc&launcher=temet_work"),
            "limit=5&order=asc&launcher=ask_kit,temet_work"
        );
        assert_eq!(join_launchers("limit=5"), "limit=5");
    }

    #[test]
    fn launchers_of_unknown_name_is_refused_with_the_names() {
        assert_eq!(launchers_of(None), Ok(Vec::new()));
        assert_eq!(
            launchers_of(Some("person, ask_kit")),
            Ok(vec!["person".to_owned(), "ask_kit".to_owned()])
        );
        assert!(launchers_of(Some("robot")).is_err_and(|e| e.contains("mike_fleet")));
    }
}
