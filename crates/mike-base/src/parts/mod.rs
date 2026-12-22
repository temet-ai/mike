use axum::extract::FromRef;
use axum::handler::Handler;
use axum::routing::{MethodRouter, delete, get, patch, post, put};

use crate::feature_toggles::{FeatureToggles, ToggleApplies};
use crate::settings::SettingMeta;
use crate::web_base::route_manifest::RouteEntry;
use crate::worker_state::WorkerSpec;

pub mod registry;
pub mod settings;
#[cfg(test)]
mod tests;

pub use registry::{register, registered};
pub use settings::{PartSettings, SettingReader};

pub struct Part<S> {
    pub name: &'static str,
    pub settings: Vec<SettingMeta>,
    pub toggles: Vec<Toggle>,
    pub jobs: Vec<Job<S>>,
    pub routes: Vec<Route<S>>,
}

impl<S> Part<S> {
    pub fn named(name: &'static str) -> Self {
        Self {
            name,
            settings: Vec::new(),
            toggles: Vec::new(),
            jobs: Vec::new(),
            routes: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct Toggle {
    pub key: &'static str,
    pub default: bool,
    pub applies: ToggleApplies,
    pub label: &'static str,
    pub description: &'static str,
}

impl Toggle {
    pub fn is_on(&self, toggles: &FeatureToggles) -> bool {
        toggles
            .of_parts
            .get(self.key)
            .copied()
            .unwrap_or(self.default)
    }
}

pub struct Job<S> {
    pub records: &'static [WorkerSpec],
    pub every_machine: Option<&'static str>,
    pub start: Box<dyn Fn(&S)>,
}

impl<S: 'static> Job<S> {
    pub fn new<T>(records: &'static [WorkerSpec], start: fn(&T)) -> Self
    where
        T: FromRef<S> + 'static,
    {
        Self {
            records,
            every_machine: None,
            start: Box::new(move |state| start(&T::from_ref(state))),
        }
    }
}

pub struct Route<S> {
    pub entry: RouteEntry,
    pub handler: MethodRouter<S>,
    pub waited: bool,
}

impl<S: Clone + Send + Sync + 'static> Route<S> {
    pub fn new<T: 'static>(entry: RouteEntry, handler: impl Handler<T, S>) -> Self {
        let handler = match entry.method {
            "GET" => get(handler),
            "POST" => post(handler),
            "PUT" => put(handler),
            "PATCH" => patch(handler),
            "DELETE" => delete(handler),
            _ => MethodRouter::new(),
        };
        Self {
            entry,
            handler,
            waited: false,
        }
    }

    pub fn waited(self) -> Self {
        Self {
            waited: true,
            ..self
        }
    }
}
