use std::collections::HashMap;
use std::os::unix::fs::PermissionsExt;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

use crate::llm::claude::bin_env::BinEnv;

type Script = HashMap<String, (&'static str, f64)>;

#[derive(Clone)]
pub struct Jev {
    pub url: String,
    asked: Arc<Mutex<Vec<Value>>>,
    script: Arc<Mutex<Script>>,
    finished: Arc<Mutex<f64>>,
    held: watch::Sender<Held>,
}

#[derive(Clone, Copy)]
struct Held {
    from: usize,
    to: usize,
}

const NONE: Held = Held {
    from: usize::MAX,
    to: usize::MAX,
};

fn locked<T>(slot: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    slot.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Jev {
    pub async fn start() -> anyhow::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let jev = Self {
            url: format!("http://{}", listener.local_addr()?),
            asked: Arc::default(),
            script: Arc::default(),
            finished: Arc::new(Mutex::new(0.1)),
            held: watch::channel(NONE).0,
        };
        let server = jev.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serve(server.clone(), stream));
            }
        });
        Ok(jev)
    }

    pub fn says(&self, criterion: &str, choice: &'static str, probability: f64) {
        locked(&self.script).insert(criterion.to_owned(), (choice, probability));
    }

    pub fn finished(&self, probability: f64) {
        *locked(&self.finished) = probability;
    }

    pub fn asked(&self) -> Vec<Value> {
        locked(&self.asked).clone()
    }

    pub fn hold_from(&self, request: usize) {
        self.held.send_replace(Held {
            from: request,
            to: usize::MAX,
        });
    }

    pub fn let_past(&self, request: usize) {
        self.held.send_replace(Held {
            from: request,
            to: request,
        });
    }

    pub fn release(&self) {
        self.held.send_replace(NONE);
    }

    pub async fn wait_for(&self, requests: usize) -> anyhow::Result<()> {
        until(|| self.asked().len() >= requests).await
    }

    fn choice(&self, criterion: &str, question: &Value) -> Value {
        let default = if question["criteria"].get("broken").is_some() {
            ("not_shown_broken", 0.9)
        } else {
            ("missing", 0.9)
        };
        let (choice, p) = locked(&self.script)
            .get(criterion)
            .copied()
            .unwrap_or(default);
        json!({"type": "choice", "choice": choice, "probabilities": {choice: p}})
    }
}

async fn body_of(stream: &mut TcpStream) -> Option<Value> {
    let mut received = Vec::new();
    loop {
        let text = String::from_utf8_lossy(&received);
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length: usize = head.lines().find_map(|line| {
                let (name, value) = line.split_once(':')?;
                name.eq_ignore_ascii_case("content-length")
                    .then(|| value.trim().parse().ok())?
            })?;
            if body.len() >= length {
                return serde_json::from_str(body).ok();
            }
        }
        if stream.read_buf(&mut received).await.ok()? == 0 {
            return None;
        }
    }
}

async fn serve(jev: Jev, mut stream: TcpStream) -> Option<()> {
    let asked = body_of(&mut stream).await?;
    let said = answer(&jev, asked).await.to_string();
    let reply = format!(
        "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{said}",
        said.len()
    );
    stream.write_all(reply.as_bytes()).await.ok()
}

async fn answer(jev: &Jev, body: Value) -> Value {
    let number = {
        let mut asked = locked(&jev.asked);
        asked.push(body.clone());
        asked.len()
    };
    let mut held = jev.held.subscribe();
    let _ = held
        .wait_for(|held| number < held.from || number > held.to)
        .await;
    let mut answers = serde_json::Map::new();
    for (key, question) in body["questions"].as_object().into_iter().flatten() {
        let text = body["state"]["criteria"][key]["text"].as_str();
        let said = match text {
            Some(text) => jev.choice(text, question),
            None => json!({"type": "noul", "noul": *locked(&jev.finished)}),
        };
        answers.insert(key.clone(), said);
    }
    json!({
        "id": format!("jev-{number}"),
        "model": "test/jev",
        "answers": answers,
        "usage": {"input_tokens": 100, "output_tokens": 5, "cost": 0.0001}
    })
}

pub async fn until(ready: impl Fn() -> bool) -> anyhow::Result<()> {
    for _ in 0..1_000 {
        if ready() {
            return Ok(());
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    anyhow::bail!("the expected state did not come")
}

pub struct Claude {
    dir: tempfile::TempDir,
    _bin: BinEnv,
}

#[derive(Debug)]
pub struct Said {
    pub from: String,
    pub input: String,
}

const SCRIPT: &str = r#"#!/bin/sh
dir=$(dirname "$0")
input=$(cat)
from=; prev=
for arg in "$@"; do [ "$prev" = "--resume" ] && from=$arg; prev=$arg; done
n=$(ls "$dir/calls" | grep -c input)
printf '%s' "$from" > "$dir/calls/$n.from"
printf '%s' "$input" > "$dir/calls/$n.input"
while [ -f "$dir/hold" ]; do sleep 0.02; done
if [ -n "$from" ] && [ ! -f "$dir/saved/$from" ]; then
  echo "No conversation found with session ID: $from" >&2; exit 1
fi
said="$dir/saved/c$n"
[ -n "$from" ] && cp "$dir/saved/$from" "$said"
printf '%s\n' "$input" >> "$said"
mark=
if grep -q kiwi "$said"; then mark=kiwi; fi
if grep -q 'turn 43' "$said" && [ ! -f "$dir/marked" ]; then mark=kiwi; touch "$dir/marked"; fi
answer=$(sed "s/MARK/$mark/g" "$dir/verdict.json")
printf '%s\n' "$answer" >> "$said"
printf '{"type":"result","subtype":"success","is_error":false,"session_id":"c%s","usage":{"input_tokens":2,"cache_read_input_tokens":900,"output_tokens":50,"cache_creation":{"ephemeral_1h_input_tokens":98}},"structured_output":%s}' "$n" "$answer"
"#;

impl Claude {
    pub fn install() -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        for folder in ["calls", "saved"] {
            std::fs::create_dir(dir.path().join(folder))?;
        }
        let bin = dir.path().join("claude");
        std::fs::write(&bin, SCRIPT)?;
        std::fs::set_permissions(&bin, std::fs::Permissions::from_mode(0o755))?;
        let claude = Self {
            _bin: BinEnv::point_at(&bin),
            dir,
        };
        claude.says(false, &[])?;
        Ok(claude)
    }

    fn path(&self, name: &str) -> PathBuf {
        self.dir.path().join(name)
    }

    pub fn says(&self, fires: bool, lines: &[(&str, &str, &str)]) -> anyhow::Result<()> {
        let checklist: Vec<Value> = lines
            .iter()
            .map(|(criterion, status, evidence)| {
                json!({"criterion": criterion, "status": status, "evidence": evidence})
            })
            .collect();
        let verdict = json!({
            "fires": fires, "confidence": 0.95, "reason": "because MARK",
            "nudge": "Say where it is. MARK", "need": "high", "checklist": checklist
        });
        Ok(std::fs::write(
            self.path("verdict.json"),
            verdict.to_string(),
        )?)
    }

    pub fn calls(&self) -> anyhow::Result<Vec<Said>> {
        let read =
            |n: usize, what: &str| std::fs::read_to_string(self.path(&format!("calls/{n}.{what}")));
        let count = std::fs::read_dir(self.path("calls"))?.count() / 2;
        (0..count)
            .map(|n| {
                Ok(Said {
                    from: read(n, "from")?,
                    input: read(n, "input")?,
                })
            })
            .collect()
    }

    pub fn forget_conversations(&self) -> anyhow::Result<()> {
        for saved in std::fs::read_dir(self.path("saved"))? {
            std::fs::remove_file(saved?.path())?;
        }
        Ok(())
    }

    pub fn saved(&self, conversation: &str) -> PathBuf {
        self.path(&format!("saved/{conversation}"))
    }

    pub fn hold(&self) -> anyhow::Result<()> {
        Ok(std::fs::write(self.path("hold"), "")?)
    }

    pub fn release(&self) -> anyhow::Result<()> {
        Ok(std::fs::remove_file(self.path("hold"))?)
    }
}
