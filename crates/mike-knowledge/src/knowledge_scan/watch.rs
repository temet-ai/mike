use super::{machine, sync::builtin_specs};
use crate::location_work::Subject;
use crate::store::persistence::knowledge_work::Claim;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};
use tokio::sync::mpsc;

const WATCH_LIMIT: usize = 512;
const ROUTE_LIMIT: usize = 512;
const CHANNEL: usize = 256;
const PER_ROUTE: usize = 32;
const PATHS_PER_HINT: usize = 128;

pub(super) struct Watches {
    registry: Arc<std::sync::Mutex<Registry>>,
    rx: mpsc::Receiver<Event>,
    overflow: Arc<AtomicBool>,
    routes: HashMap<i64, Route>,
}
struct Registry {
    watcher: Option<RecommendedWatcher>,
    dirs: HashSet<PathBuf>,
}

impl Watches {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel(CHANNEL);
        let overflow = Arc::new(AtomicBool::new(false));
        let flag = overflow.clone();
        let watcher =
            notify::recommended_watcher(move |event: notify::Result<Event>| match event {
                Ok(e) if matches!(e.kind, EventKind::Access(_)) && !e.need_rescan() => (),
                Ok(e) if !e.need_rescan() && !e.paths.is_empty() && e.paths.len() <= 16 => {
                    if tx.try_send(e).is_err() {
                        flag.store(true, Ordering::Release);
                    }
                }
                _ => flag.store(true, Ordering::Release),
            })
            .map_err(
                |e| tracing::warn!(error=%e,"knowledge watcher unavailable, using reconciliation"),
            )
            .ok();
        Self {
            registry: Arc::new(std::sync::Mutex::new(Registry {
                watcher,
                dirs: HashSet::new(),
            })),
            rx,
            overflow,
            routes: HashMap::new(),
        }
    }

    #[cfg(test)]
    pub(super) fn check_limits(&self) -> anyhow::Result<usize> {
        let registry = self
            .registry
            .lock()
            .map_err(|_| anyhow::anyhow!("watch registry poisoned"))?;
        assert!(registry.dirs.len() <= WATCH_LIMIT);
        assert!(self.routes.len() <= ROUTE_LIMIT);
        Ok(self.routes.len())
    }

    #[cfg(test)]
    pub(super) fn set_overflow(&self) {
        self.overflow.store(true, Ordering::Release);
    }

    pub async fn event(&mut self) -> Event {
        match self.rx.recv().await {
            Some(event) => event,
            None => std::future::pending().await,
        }
    }

    pub fn hints(&mut self, first: Option<Event>) -> Value {
        let overflow = self.overflow.swap(false, Ordering::AcqRel);
        let mut paths = HashSet::new();
        for event in first
            .into_iter()
            .chain(std::iter::from_fn(|| self.rx.try_recv().ok()))
            .take(CHANNEL)
        {
            paths.extend(event.paths);
        }
        let mut hints = route(&self.routes, &paths);
        if overflow {
            tracing::warn!("knowledge watch overflow, scheduling inventories");
            let unnamed: Vec<_> = self
                .routes
                .keys()
                .filter(|id| !hints.contains_key(id))
                .copied()
                .collect();
            for id in unnamed {
                hints.insert(id, json!({"id":id,"reason":"overflow","paths":[]}));
            }
        }
        hints.into_values().collect()
    }

    pub fn prepare(&mut self, job: &Claim, home: &Path) -> impl FnOnce() + Send + 'static {
        let registry = self.registry.clone();
        let mut roots = roots(job, home);
        if self.routes.len() >= ROUTE_LIMIT && !self.routes.contains_key(&job.id) {
            metrics::counter!("knowledge_scan_watch_fallback").increment(1);
            roots.clear();
        } else {
            self.routes.insert(
                job.id,
                Route {
                    paths: roots.clone(),
                    catalog: job.purpose == "catalog",
                },
            );
        }
        let catalog = job.purpose == "catalog";
        move || {
            let mut dirs = HashSet::new();
            for path in &roots {
                if let Some(parent) = path.ancestors().skip(1).find(|p| p.is_dir()) {
                    dirs.insert(parent.to_owned());
                }
                if !catalog && path.is_dir() {
                    directories(path, &mut dirs);
                }
            }

            if let Ok(mut state) = registry.lock() {
                state.install(dirs);
            }
        }
    }
}

impl Registry {
    fn install(&mut self, dirs: HashSet<PathBuf>) {
        for dir in dirs {
            if self.dirs.len() >= WATCH_LIMIT {
                metrics::counter!("knowledge_scan_watch_fallback").increment(1);
                break;
            }
            if self.dirs.contains(&dir) {
                continue;
            }
            if let Some(w) = &mut self.watcher {
                match w.watch(&dir, RecursiveMode::NonRecursive) {
                    Ok(()) => {
                        self.dirs.insert(dir);
                    }
                    Err(error) => {
                        tracing::debug!(%error,"knowledge watch failed, using reconciliation")
                    }
                }
            }
        }
    }
}

fn directories(root: &Path, dirs: &mut HashSet<PathBuf>) {
    let mut stack = vec![root.to_owned()];
    while let Some(dir) = stack.pop() {
        if dirs.len() >= PER_ROUTE {
            break;
        }
        if !dirs.insert(dir.clone()) {
            continue;
        }
        let Ok(entries) = std::fs::read_dir(dir) else {
            continue;
        };
        for entry in entries.flatten().take(512) {
            if stack.len() + dirs.len() >= PER_ROUTE {
                break;
            }
            if entry.file_type().is_ok_and(|t| t.is_dir())
                && !matches!(
                    entry.file_name().to_str(),
                    Some(".git" | "node_modules" | "target" | ".venv")
                )
            {
                stack.push(entry.path());
            }
        }
    }
}

fn roots(job: &Claim, home: &Path) -> Vec<PathBuf> {
    let checkout = Path::new(job.checkout.as_deref().unwrap_or_default());
    match job.subject() {
        Subject::Machine(_) => machine::machine_specs(home)
            .into_iter()
            .map(|s| s.root)
            .collect(),
        Subject::Catalog(_) => {
            let mut roots = vec![checkout.join(".mike/knowledge.json")];
            roots.extend(
                builtin_specs(&checkout.to_string_lossy(), home)
                    .into_iter()
                    .filter(|s| s.root != checkout)
                    .map(|s| s.root),
            );
            roots
        }
        Subject::Checkout(_) => [
            ".git/config",
            ".git/HEAD",
            ".git/refs/remotes/origin/HEAD",
            ".mike/knowledge.json",
            "AGENTS.md",
            "CLAUDE.md",
            "CLAUDE.local.md",
            ".claude/CLAUDE.md",
            ".claude/agents",
            ".claude/rules",
            ".claude/skills",
        ]
        .map(|p| checkout.join(p))
        .into(),
        Subject::Source(_) => {
            let Ok(spec) = job.spec() else {
                return Vec::new();
            };
            let mut paths = spec.scope.extras;
            if spec.scope.includes.is_empty() {
                paths.push(spec.root);
            } else {
                paths.extend(spec.scope.includes.iter().map(|p| spec.root.join(p)));
            }
            paths
        }
    }
}

struct Route {
    paths: Vec<PathBuf>,
    catalog: bool,
}

fn route(routes: &HashMap<i64, Route>, paths: &HashSet<PathBuf>) -> HashMap<i64, Value> {
    let mut hints = HashMap::new();
    for (id, roots) in routes {
        let matches: Vec<_> = paths
            .iter()
            .filter(|path| {
                roots
                    .paths
                    .iter()
                    .any(|r| (!roots.catalog && path.starts_with(r)) || r.starts_with(path))
            })
            .take(PATHS_PER_HINT)
            .collect();
        if matches.is_empty() {
            continue;
        }
        hints.insert(*id, json!({"id":id,"paths":matches,"reason":"filesystem"}));
    }
    hints
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rename_and_bursts_preserve_both_sources_and_skip_unrelated_catalogs() -> anyhow::Result<()> {
        let mut routes = HashMap::new();
        for (id, path) in [(1, "/a"), (2, "/b"), (3, "/c"), (4, "/a")] {
            routes.insert(
                id,
                Route {
                    paths: vec![path.into()],
                    catalog: id == 4,
                },
            );
        }
        let paths = HashSet::from([PathBuf::from("/a/old"), PathBuf::from("/b/new")]);
        let hints = route(&routes, &paths);
        let ids = hints.into_keys().collect::<HashSet<_>>();
        assert_eq!(ids, HashSet::from([1, 2]));
        let burst: HashSet<_> = (0..129).map(|i| PathBuf::from(format!("/a/{i}"))).collect();
        let hints = route(&routes, &burst);
        let named: HashSet<PathBuf> = serde_json::from_value(hints[&1]["paths"].clone())?;
        assert_eq!(named.len(), PATHS_PER_HINT);
        assert!(named.is_subset(&burst));
        Ok(())
    }

    #[test]
    fn overflow_keeps_the_received_name_and_hints_each_route_once() -> anyhow::Result<()> {
        let mut watches = Watches::new();
        for (id, path) in [(1, "/a"), (2, "/b"), (3, "/c")] {
            watches.routes.insert(
                id,
                Route {
                    paths: vec![path.into()],
                    catalog: false,
                },
            );
        }
        watches.set_overflow();
        let event = Event::new(EventKind::Any).add_path("/a/one.md".into());
        let hints = watches.hints(Some(event));
        let mut hints = hints
            .as_array()
            .cloned()
            .ok_or_else(|| anyhow::anyhow!("missing hints"))?;
        hints.sort_by_key(|h| h["id"].as_i64());
        assert_eq!(
            hints,
            [
                json!({"id":1,"reason":"filesystem","paths":["/a/one.md"]}),
                json!({"id":2,"reason":"overflow","paths":[]}),
                json!({"id":3,"reason":"overflow","paths":[]}),
            ]
        );
        assert_eq!(watches.hints(None), json!([]));
        Ok(())
    }
}
