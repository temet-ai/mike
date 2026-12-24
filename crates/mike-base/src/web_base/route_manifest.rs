pub use axum::extract::FromRef;
use axum::handler::Handler;
use axum::routing::{MethodRouter, delete, get, patch, post, put};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    Tool(&'static str),
    AggregatedInto(&'static str),
    Resource(&'static str),
    Exempt { reason: &'static str },
}

#[derive(Debug, Clone, Copy)]
pub struct RouteEntry {
    pub method: &'static str,
    pub path: &'static str,
    pub coverage: Coverage,
}

pub const fn route(method: &'static str, path: &'static str, coverage: Coverage) -> RouteEntry {
    RouteEntry {
        method,
        path,
        coverage,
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
