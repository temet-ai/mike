use std::any::Any;
use std::collections::HashMap;
use std::marker::PhantomData;
use std::sync::Arc;

use chrono::{DateTime, Utc};
use serde::Serialize;
use serde::de::DeserializeOwned;

use super::session_memos;
use crate::state_store::rows::MemoKind;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Read<T> {
    Known(Option<T>),
    Unknown,
}

impl<T> Read<T> {
    pub fn is_unknown(&self) -> bool {
        matches!(self, Read::Unknown)
    }

    pub fn known(self) -> Option<Option<T>> {
        match self {
            Read::Known(value) => Some(value),
            Read::Unknown => None,
        }
    }

    pub fn map<U>(self, f: impl FnOnce(T) -> U) -> Read<U> {
        match self {
            Read::Known(value) => Read::Known(value.map(f)),
            Read::Unknown => Read::Unknown,
        }
    }
}

#[derive(Clone)]
pub(super) enum Stored {
    Raw(Arc<serde_json::Value>),
    Decoded(Arc<dyn Any + Send + Sync>),
}

#[derive(Clone)]
pub(super) struct Memo {
    pub value: Stored,
    pub expires_at: Option<DateTime<Utc>>,
}

impl Memo {
    pub fn expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at.is_some_and(|at| at <= now)
    }
}

pub(super) fn live<'a>(
    memos: &'a mut HashMap<String, Memo>,
    subkey: &str,
    now: DateTime<Utc>,
) -> Option<&'a mut Memo> {
    if memos.get(subkey).is_some_and(|memo| memo.expired(now)) {
        memos.remove(subkey);
        return None;
    }
    memos.get_mut(subkey)
}

pub(super) fn decode_in<T>(memo: &mut Memo) -> Option<Arc<T>>
where
    T: DeserializeOwned + Send + Sync + 'static,
{
    let decoded: Arc<T> = match &memo.value {
        Stored::Decoded(any) => return any.clone().downcast::<T>().ok(),
        Stored::Raw(json) => match serde_json::from_value::<T>(json.as_ref().clone()) {
            Ok(value) => Arc::new(value),
            Err(error) => {
                tracing::warn!(%error, "a saved state memo no longer decodes; reading it as absent");
                return None;
            }
        },
    };
    memo.value = Stored::Decoded(decoded.clone() as Arc<dyn Any + Send + Sync>);
    Some(decoded)
}

pub(super) fn decode_all<'a, T>(
    memos: impl Iterator<Item = (&'a String, &'a mut Memo)>,
    now: DateTime<Utc>,
) -> Vec<(String, Arc<T>)>
where
    T: DeserializeOwned + Send + Sync + 'static,
{
    memos
        .filter(|(_, memo)| !memo.expired(now))
        .filter_map(|(subkey, memo)| decode_in::<T>(memo).map(|value| (subkey.clone(), value)))
        .collect()
}

pub struct MemoView<T> {
    kind: MemoKind,
    _value: PhantomData<fn() -> T>,
}

impl<T> MemoView<T>
where
    T: Serialize + DeserializeOwned + Send + Sync + 'static,
{
    pub const fn new(kind: MemoKind) -> Self {
        Self {
            kind,
            _value: PhantomData,
        }
    }

    pub fn kind(&self) -> MemoKind {
        self.kind
    }

    pub fn get(&self, session: &str, subkey: &str) -> Read<Arc<T>> {
        session_memos().get::<T>(session, self.kind, subkey)
    }

    pub fn entries(&self, session: &str) -> Read<Vec<(String, Arc<T>)>> {
        session_memos().entries::<T>(session, self.kind)
    }

    pub fn put(&self, session: &str, subkey: &str, value: T, expires_at: Option<DateTime<Utc>>) {
        session_memos().put(session, self.kind, subkey, value, expires_at);
    }

    pub fn delete(&self, session: &str, subkey: &str) {
        session_memos().delete(session, self.kind, subkey);
    }
}
