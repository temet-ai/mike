use crate::store::persistence::pool::settings_named_by;

pub fn redact_url(value: &str) -> String {
    if value.trim().is_empty() {
        return String::new();
    }
    let readable = |url: &url::Url| url.has_host() && !url.path().contains('@');
    let Some(mut url) = url::Url::parse(value).ok().filter(readable) else {
        return if is_a_plain_address(value) {
            value.to_owned()
        } else {
            "<redacted>".to_owned()
        };
    };
    let user_may_be_a_token =
        !matches!(url.scheme(), "postgres" | "postgresql") && !url.username().is_empty();
    if !user_may_be_a_token
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
    {
        return value.to_owned();
    }
    if user_may_be_a_token {
        let _ = url.set_username("***");
    }
    if url.password().is_some() {
        let _ = url.set_password(Some("***"));
    }
    let named: Vec<String> = settings_named_by(value)
        .iter()
        .map(|name| format!("options[{name}]=***"))
        .collect();
    url.set_query((!named.is_empty()).then(|| named.join("&")).as_deref());
    url.set_fragment(None);
    url.to_string()
}

fn is_a_plain_address(value: &str) -> bool {
    let (has_scheme, rest) = match value.split_once("://") {
        Some((_, rest)) => (true, rest),
        None => (false, value),
    };
    let names_a_port = || {
        let authority = rest.split('/').next().unwrap_or_default();
        authority.rsplit_once(':').is_some_and(|(host, port)| {
            !host.is_empty() && !port.is_empty() && port.bytes().all(|b| b.is_ascii_digit())
        })
    };
    (has_scheme || names_a_port())
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-._:/[]".contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redact_url_masks_password_segment() {
        let redacted = redact_url("postgres://proxy:secret@localhost:6666/claude_proxy");
        assert_eq!(
            redacted, "postgres://proxy:***@localhost:6666/claude_proxy",
            "password must be replaced with `***`"
        );
    }

    #[test]
    fn redact_url_leaves_hostname_intact_when_no_password() {
        let redacted = redact_url("postgres://proxy@localhost/db");
        assert_eq!(redacted, "postgres://proxy@localhost/db");
    }

    #[test]
    fn redact_url_hides_unparseable_values() {
        assert_eq!(redact_url(""), "");
        assert_eq!(redact_url("not a url"), "<redacted>");
        assert_eq!(
            redact_url("ada:se-cret@db.example:5432/proxy"),
            "<redacted>"
        );
        assert_eq!(
            redact_url("postgres://localhost/db"),
            "postgres://localhost/db"
        );
    }
    #[test]
    fn redact_url_removes_query_credentials_and_fragments() {
        let result = redact_url("postgres://u:p@localhost/db?password=planted-secret#other-secret");
        assert_eq!(result, "postgres://u:***@localhost/db");
    }

    #[test]
    fn redact_url_names_the_settings_the_url_gives_without_their_values() {
        for query in [
            "options[lock_timeout]=60s&password=planted-secret&options[app.key]=planted-secret",
            "options=-c%20lock_timeout%3D60s%20-c%20app.key%3Dplanted-secret",
            "options=-c%20lock_timeout%3D60s%20-c%20app.key%3Dabc%5C%20planted-secret%3Dx",
        ] {
            assert_eq!(
                redact_url(&format!("postgres://u:p@localhost/db?{query}")),
                "postgres://u:***@localhost/db?options[lock_timeout]=***&options[app.key]=***"
            );
        }
    }

    #[test]
    fn redact_url_of_a_service_hides_the_user_as_well_and_keeps_a_plain_address() {
        assert_eq!(
            redact_url("https://a-token@gateway.example/v1"),
            "https://***@gateway.example/v1"
        );
        assert_eq!(
            redact_url("https://ada:pw@gateway.example/v1?key=k"),
            "https://***:***@gateway.example/v1"
        );
        assert_eq!(
            redact_url("https://gateway.example"),
            "https://gateway.example"
        );
        assert_eq!(
            redact_url("grpc://a-token@collector.example:4317"),
            "grpc://***@collector.example:4317"
        );
    }

    #[test]
    fn redact_url_of_a_plain_address_with_a_mistake_is_shown_as_it_is() {
        for mistaken in [
            "gpu.example:7999",
            "http://gpu.example:99999/v1",
            "http://[::1/v1",
        ] {
            assert_eq!(redact_url(mistaken), mistaken);
        }
        for with_a_secret in [
            "http://ada:pw@gpu.example:99999/v1",
            "ada:pw@http://gpu.example:7999",
            "postgres://ada:5/pw@db.example/proxy",
            "postgres://ada:/pw@db.example/proxy",
            "http://ada:/pw@gpu.example/v1",
            "gpu.example:7999/v1?key=k",
            "a-token",
            "ada:pw",
        ] {
            assert_eq!(redact_url(with_a_secret), "<redacted>", "{with_a_secret}");
        }
    }
}
