use std::collections::HashMap;
use std::sync::{Mutex, OnceLock, PoisonError};

pub const PREFIX: &str = "setting:";

pub(super) fn stored_name(key: &str) -> &'static str {
    static NAMES: OnceLock<Mutex<HashMap<String, &'static str>>> = OnceLock::new();
    let mut names = NAMES
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(name) = names.get(key) {
        return name;
    }
    let name: &'static str = Box::leak(format!("{PREFIX}{key}").into_boxed_str());
    names.insert(key.to_owned(), name);
    name
}
