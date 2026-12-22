use serde_json::json;

use super::{RerankConfig, assign_rerank_key};
use crate::settings::SETTINGS_META;

fn rerank_keys() -> Vec<&'static str> {
    SETTINGS_META
        .iter()
        .map(|meta| meta.key)
        .filter(|key| key.starts_with("rerank."))
        .collect()
}

#[test]
fn every_registered_rerank_key_assigns_its_own_default() {
    for key in rerank_keys() {
        let meta = SETTINGS_META.iter().find(|m| m.key == key);
        let default = meta.map(|m| m.default.clone()).unwrap_or_default();
        let mut config = RerankConfig::default();

        assert!(assign_rerank_key(&mut config, key, &default), "{key}");
        assert_eq!(config, RerankConfig::default(), "{key} default differs");
    }
}

#[test]
fn an_unknown_rerank_key_assigns_nothing() {
    let mut config = RerankConfig::default();

    assert!(!assign_rerank_key(&mut config, "rerank.nope", &json!(1)));
    assert_eq!(config, RerankConfig::default());
}
