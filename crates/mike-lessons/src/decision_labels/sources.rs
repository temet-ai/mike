use std::future::Future;
use std::pin::Pin;
use std::sync::OnceLock;

use crate::store::persistence::PersistHandle;

pub type Failures = Vec<String>;
pub type Collect =
    for<'a> fn(&'a PersistHandle) -> Pin<Box<dyn Future<Output = Failures> + Send + 'a>>;

static COLLECT: OnceLock<Collect> = OnceLock::new();

pub fn install(collect: Collect) {
    COLLECT.get_or_init(|| collect);
}

pub(super) async fn collect(persist: &PersistHandle) -> Failures {
    match COLLECT.get() {
        Some(collect) => collect(persist).await,
        None => vec!["decision evidence sources were never installed".to_owned()],
    }
}
