mod awake;
mod kept;
mod known;
mod rehearsal;
pub mod shape;
pub mod text;

#[cfg(test)]
mod tests;
#[cfg(test)]
mod text_tests;

use std::collections::BTreeMap;
use std::sync::{Arc, LazyLock, PoisonError};
use std::time::Duration;

use arc_swap::ArcSwapOption;
use serde_json::{Map, Value, json};
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::local::{HTTP, Read};
use super::parts::Parts;
use super::routes::Corrections;
use super::sheet;
use crate::analysis::embeddings::egress::{is_loopback_url, url_host};
use crate::llm::LlmError;
use crate::llm::decisions::{DecisionRequest, schema_error};
use kept::{Kept, Split};
use known::{Asked, Page, Part, Reader};

const READ: &str = "/read";
const ABOUT: &str = "/reader";
const TOKENIZER: &str = "/tokenizer";
const NAME: &str = "x-reader";
const NEWEST: &str = "x-newest";
const NO_READER: [u16; 3] = [400, 404, 405];
const LOOK_AGAIN: [u16; 2] = [404, 409];
const WITHIN: Duration = Duration::from_secs(1);
const LATE: Duration = Duration::from_millis(15);
const LOADED_WITHIN: Duration = Duration::from_secs(10);
const LOOK_AGAIN_AFTER: Duration = Duration::from_secs(30);
const AWAY_FOR: Duration = Duration::from_secs(1);
const RESTS_AFTER: Duration = Duration::from_secs(3);

struct Server {
    url: String,
    reader: Result<Option<Reader>, String>,
    seen: Instant,
    asked: std::sync::Mutex<Option<Instant>>,
    woke: std::sync::Mutex<Option<Instant>>,
    kept: Kept,
}

impl Server {
    fn with(url: String, reader: Result<Option<Reader>, String>) -> Self {
        Self {
            url,
            reader,
            seen: Instant::now(),
            asked: std::sync::Mutex::new(None),
            woke: std::sync::Mutex::new(None),
            kept: Kept::new(),
        }
    }
    fn asked_after_a_rest(&self, real: bool) -> bool {
        let mut asked = self.asked.lock().unwrap_or_else(PoisonError::into_inner);
        let rested = asked.is_none_or(|last| last.elapsed() > RESTS_AFTER);
        if real || rested {
            *asked = Some(Instant::now());
        }
        rested
    }

    fn still_holds(&self, url: &str) -> bool {
        self.url == url
            && match &self.reader {
                Ok(Some(_)) => true,
                Ok(None) => self.seen.elapsed() < LOOK_AGAIN_AFTER,
                Err(_) => self.seen.elapsed() < AWAY_FOR,
            }
    }
}

static SERVER: LazyLock<ArcSwapOption<Server>> = LazyLock::new(ArcSwapOption::empty);
static LOOKING: Mutex<()> = Mutex::const_new(());

pub(super) struct Answers {
    pub read: BTreeMap<String, Read>,
    pub by: String,
}

fn failed(error: reqwest::Error) -> LlmError {
    if error.is_timeout() {
        return LlmError::Timeout;
    }
    LlmError::Transport(error.without_url().to_string())
}

async fn get(url: &str, path: &str) -> Result<Vec<u8>, LlmError> {
    let http = client()?;
    let reply = http.get(format!("{url}{path}")).timeout(LOADED_WITHIN);
    let reply = reply.send().await.map_err(failed)?;
    if !reply.status().is_success() {
        return Err(LlmError::Http {
            status: reply.status().as_u16(),
        });
    }
    Ok(reply.bytes().await.map_err(failed)?.to_vec())
}

async fn look(url: &str) -> Result<Option<Reader>, LlmError> {
    let about = match get(url, ABOUT).await {
        Err(LlmError::Http { status }) if NO_READER.contains(&status) => return Ok(None),
        about => about?,
    };
    let tokenizer = get(url, TOKENIZER).await?;
    let reader = Reader::new(&about, &tokenizer).map_err(schema_error)?;
    Ok(Some(reader))
}

fn seen_before(url: &str) -> Option<Arc<Server>> {
    SERVER.load_full().filter(|server| server.still_holds(url))
}

async fn server_at(url: &str) -> Arc<Server> {
    if let Some(server) = seen_before(url) {
        return server;
    }
    let _one_looks = LOOKING.lock().await;
    if let Some(server) = seen_before(url) {
        return server;
    }
    let reader = look(url).await.map_err(|error| error.to_string());
    let server = Arc::new(Server::with(url.to_owned(), reader));
    SERVER.store(Some(server.clone()));
    server
}

async fn change_to_the_newest(url: String) {
    let Ok(_one_looks) = LOOKING.try_lock() else {
        return;
    };
    if let Ok(Some(reader)) = look(&url).await {
        SERVER.store(Some(Arc::new(Server::with(url, Ok(Some(reader))))));
    }
}

pub(super) fn name_at(url: &str) -> Option<String> {
    let server = SERVER.load();
    let server = server.as_ref().filter(|server| server.url == url)?;
    let reader = server.reader.as_ref().ok()?.as_ref()?;
    Some(reader.name().to_owned())
}

fn sent(pages: &[Page]) -> Vec<u8> {
    let count = |n: usize| u32::try_from(n).unwrap_or(0);
    let mut words = vec![count(pages.len())];
    for page in pages {
        words.extend([count(page.shared.len()), count(page.parts.len())]);
        words.extend(&page.shared);
        for part in &page.parts {
            let sizes = [part.ids.len(), part.marks.len(), part.asked.len()];
            words.extend(sizes.map(count));
            words.extend(&part.ids);
            words.extend(&part.marks);
            words.extend(part.asked.iter().map(|asked| asked.question));
        }
    }
    words.into_iter().flat_map(u32::to_le_bytes).collect()
}

fn scores(body: &[u8]) -> Option<Vec<Vec<f32>>> {
    let (words, []) = body.as_chunks::<4>() else {
        return None;
    };
    let mut words = words.iter().copied();
    let mut all = Vec::new();
    while let Some(count) = words.next().map(u32::from_le_bytes) {
        let count = usize::try_from(count).ok()?;
        let some: Vec<f32> = words.by_ref().take(count).map(f32::from_le_bytes).collect();
        if some.len() != count {
            return None;
        }
        all.push(some);
    }
    Some(all)
}

fn tokens(pages: &[Page]) -> usize {
    let of_page = |page: &Page| {
        page.shared.len() + page.parts.iter().map(|part| part.ids.len()).sum::<usize>()
    };
    pages.iter().map(of_page).sum()
}

struct Reply {
    engine_ms: Option<f64>,
    newest: Option<String>,
    body: Vec<u8>,
}

async fn once(url: &str, name: &str, body: Vec<u8>) -> Result<Reply, LlmError> {
    let request = client()?
        .post(format!("{url}{READ}"))
        .header(NAME, name)
        .timeout(WITHIN)
        .body(body);
    let reply = request.send().await.map_err(failed)?;
    let status = reply.status();
    let header = |name: &str| {
        let value = reply.headers().get(name)?.to_str().ok()?;
        Some(value.to_owned())
    };
    let engine_ms = header("x-read-ms").and_then(|ms| ms.parse().ok());
    let newest = header(NEWEST);
    let body = reply.bytes().await.map_err(failed)?.to_vec();
    if !status.is_success() {
        return Err(LlmError::Http {
            status: status.as_u16(),
        });
    }
    Ok(Reply {
        engine_ms,
        newest,
        body,
    })
}

async fn first_reply<F>(send: impl Fn() -> F) -> Result<Reply, LlmError>
where
    F: Future<Output = Result<Reply, LlmError>>,
{
    let first = send();
    tokio::pin!(first);
    if let Ok(reply) = tokio::time::timeout(LATE, &mut first).await {
        return reply;
    }
    let second = send();
    tokio::pin!(second);
    tokio::select! {
        Ok(reply) = &mut first => Ok(reply),
        Ok(reply) = &mut second => Ok(reply),
        else => Err(LlmError::Timeout),
    }
}

fn follow(url: &str, reader: &Reader, reply: &Reply) {
    let newest = reply.newest.as_deref();
    if newest.is_some_and(|newest| newest != reader.name()) {
        tokio::spawn(change_to_the_newest(url.to_owned()));
    }
}
pub async fn preload(overlay: &crate::settings::SettingsOverlay) {
    let url = overlay.decisions_local_url.trim().trim_end_matches('/');
    if overlay.semantic_allow_remote_embedding || is_loopback_url(url) {
        server_at(url).await;
    }
}

pub(super) fn activity(url: &str) {
    if let Some(host) = other_machine(url) {
        awake::expected(&host);
    }
    tokio::spawn(wake(url.to_owned()));
}

async fn wake(url: String) {
    let server = server_at(&url).await;
    let Ok(Some(reader)) = &server.reader else {
        return;
    };
    if !server.asked_after_a_rest(false) {
        return;
    }
    if let Ok(reply) = once(&url, reader.name(), sent(&[])).await {
        *server.woke.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
        follow(&url, reader, &reply);
    }
}

fn keep_warm() {
    if let Some(server) = SERVER.load_full()
        && let Ok(Some(reader)) = &server.reader
    {
        rehearsal::rehearse(reader);
    }
}

fn other_machine(url: &str) -> Option<String> {
    url_host(url).filter(|_| !is_loopback_url(url))
}

async fn ask(
    server: &Server,
    reader: &Reader,
    pages: &[Page],
    parts: &Parts,
) -> Result<Vec<Vec<f32>>, LlmError> {
    let url = server.url.as_str();
    let asked = Instant::now();
    parts.asking();
    server.asked_after_a_rest(true);
    let woke = server
        .woke
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some(woke) = woke {
        parts.after_wake(asked.saturating_duration_since(woke));
    }
    if let Some(host) = other_machine(url) {
        awake::called(&host);
    }
    let body = sent(pages);
    let reply = first_reply(|| once(url, reader.name(), body.clone())).await;
    let timings = json!({
        "prompt_ms": reply.as_ref().ok().and_then(|reply| reply.engine_ms),
        "predicted_ms": 0.0, "prompt_n": tokens(pages), "cache_n": 0, "predicted_n": 0,
    });
    parts.asked(asked.elapsed(), &json!({ "timings": timings }));
    let reply = reply?;
    follow(url, reader, &reply);
    scores(&reply.body).ok_or_else(|| schema_error("the reader's scores are cut off".to_owned()))
}

fn fits(asked: &Asked, shares: &[f32]) -> bool {
    let sound = |share: &f32| share.is_finite() && *share >= 0.0;
    shares.len() == asked.answers.len()
        && shares.iter().all(sound)
        && shares.iter().sum::<f32>() > 0.0
}

async fn scored(
    server: &Server,
    reader: &Reader,
    pages: Vec<Page>,
    parts: &Parts,
) -> Result<Vec<(Part, Vec<Vec<f32>>)>, LlmError> {
    let Split { open, mut known } = server.kept.split(pages);
    parts.remembered(known.iter().map(|(part, _)| part.asked.len()).sum());
    if open.is_empty() {
        return Ok(known);
    }
    let read = ask(server, reader, &open, parts).await?;
    let asked = || {
        let parts = open.iter().flat_map(|page| &page.parts);
        parts.flat_map(|part| &part.asked)
    };
    let all_fit = asked().count() == read.len()
        && asked()
            .zip(&read)
            .all(|(asked, shares)| fits(asked, shares));
    if !all_fit {
        return Err(schema_error(
            "the reader's shares do not fit the questions".to_owned(),
        ));
    }
    let mut read = read.into_iter();
    for Page { shared, parts } in open {
        for part in parts {
            let scores = read.by_ref().take(part.asked.len()).collect();
            server.kept.keep(&shared, &part, &scores);
            known.push((part, scores));
        }
    }
    Ok(known)
}

async fn answers(
    server: &Server,
    reader: &Reader,
    point: &str,
    request: &DecisionRequest,
    parts: &Parts,
) -> Result<Answers, LlmError> {
    let pages = reader.pages(point, request);
    let input_tokens = tokens(&pages);
    let scored = scored(server, reader, pages, parts).await?;
    let replies: Map<String, Value> = scored
        .iter()
        .flat_map(|(part, scores)| part.asked.iter().zip(scores))
        .filter_map(|(asked, scores)| {
            let reply = asked.reply(request.questions.get(&asked.key)?, scores)?;
            Some((asked.key.clone(), reply))
        })
        .collect();
    let reply = json!({"answers": replies, "usage": {"input_tokens": input_tokens}});
    Ok(Answers {
        read: sheet::read(&Corrections::default(), point, request, &reply)?,
        by: reader.name().to_owned(),
    })
}

pub(super) async fn answer(
    url: &str,
    point: &str,
    request: &DecisionRequest,
    parts: &Parts,
) -> Option<Result<Answers, LlmError>> {
    for last in [false, true] {
        let server = server_at(url).await;
        let reader = match &server.reader {
            Ok(reader) => reader.as_ref()?,
            Err(away) => return Some(Err(LlmError::Transport(away.clone()))),
        };
        match answers(&server, reader, point, request, parts).await {
            Err(LlmError::Http { status }) if LOOK_AGAIN.contains(&status) && !last => {
                SERVER.store(None);
            }
            done => return Some(done),
        }
    }
    None
}

fn client() -> Result<&'static reqwest::Client, LlmError> {
    HTTP.as_ref()
        .ok_or_else(|| LlmError::Transport("no HTTP client".to_owned()))
}
