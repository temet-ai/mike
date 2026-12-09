use super::egress::{ALLOW_REMOTE_SETTING, is_loopback_url, permit};
use super::{EmbedError, EmbeddingConfig, EmbeddingService};

fn remote(allow_remote: bool) -> EmbeddingConfig {
    EmbeddingConfig {
        enabled: true,
        url: "http://192.0.2.10:11434/v1".to_owned(),
        allow_remote,
        ..EmbeddingConfig::default()
    }
}

#[test]
fn permit_remote_url_flag_off_refuses() {
    assert!(matches!(
        permit(&remote(false)),
        Err(EmbedError::Refused(_))
    ));
}

#[test]
fn permit_remote_url_flag_on_allows() {
    assert!(permit(&remote(true)).is_ok());
}

#[test]
fn permit_loopback_url_flag_off_allows() {
    let config = EmbeddingConfig {
        enabled: true,
        url: "http://127.0.0.1:11434/v1".to_owned(),
        ..EmbeddingConfig::default()
    };
    assert!(permit(&config).is_ok());
}

#[test]
fn is_loopback_url_machine_host_name_not_loopback() {
    assert!(!is_loopback_url("http://omit:11434/v1"));
}

#[tokio::test]
async fn embed_query_remote_url_flag_off_refused_before_request() {
    let service = EmbeddingService::new(&remote(false));
    let result = service.embed_query("a prompt").await;
    assert!(matches!(result, Err(EmbedError::Refused(_))), "{result:?}");
}

#[tokio::test]
async fn embed_documents_remote_url_flag_off_refused_before_request() {
    let service = EmbeddingService::new(&remote(false));
    let result = service.embed_documents(&["a turn".to_owned()]).await;
    assert!(matches!(result, Err(EmbedError::Refused(_))), "{result:?}");
}

#[test]
fn apply_setting_allow_remote_sets_flag() {
    let service = EmbeddingService::new(&remote(false));
    assert!(service.apply_setting(ALLOW_REMOTE_SETTING, &serde_json::json!(true)));
    assert!(service.current_config().allow_remote);
    assert!(service.apply_stored_setting(ALLOW_REMOTE_SETTING, &serde_json::json!(false)));
    assert!(!service.current_config().allow_remote);
}

#[test]
fn apply_setting_allow_remote_non_bool_rejected() {
    let service = EmbeddingService::new(&remote(false));
    assert!(!service.apply_setting(ALLOW_REMOTE_SETTING, &serde_json::json!("yes")));
    assert!(!service.current_config().allow_remote);
}
