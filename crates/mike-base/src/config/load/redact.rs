pub fn redact_url(value: &str) -> String {
    if value.trim().is_empty() {
        return String::new();
    }
    let Some(mut url) = url::Url::parse(value).ok().filter(url::Url::has_host) else {
        return "<redacted>".to_owned();
    };
    let named_by_a_token = url.scheme().starts_with("http") && !url.username().is_empty();
    if !named_by_a_token
        && url.password().is_none()
        && url.query().is_none()
        && url.fragment().is_none()
    {
        return value.to_owned();
    }
    if named_by_a_token {
        let _ = url.set_username("***");
    }
    if url.password().is_some() {
        let _ = url.set_password(Some("***"));
    }
    url.set_query(None);
    url.set_fragment(None);
    url.to_string()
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
    }
}
