use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use serde_json::{Value, json};
use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::watch;

use crate::analysis::{EmbeddingConfig, EmbeddingService};
use crate::lesson_worker::session_consolidation_tests::fixtures::unit_vec;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Reply {
    Vector,
    Status(u16),
    Hold,
}

#[derive(Clone)]
pub struct Embedder {
    rules: Arc<Mutex<Vec<(String, Reply)>>>,
    asked: Arc<watch::Sender<Vec<String>>>,
    released: Arc<watch::Sender<bool>>,
    url: String,
}

fn lock<T>(held: &Mutex<T>) -> MutexGuard<'_, T> {
    held.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Embedder {
    pub async fn start() -> anyhow::Result<Self> {
        let listener = TcpListener::bind("127.0.0.1:0").await?;
        let embedder = Self {
            rules: Arc::default(),
            asked: Arc::new(watch::channel(Vec::new()).0),
            released: Arc::new(watch::channel(false).0),
            url: format!("http://{}", listener.local_addr()?),
        };
        let serving = embedder.clone();
        tokio::spawn(async move {
            while let Ok((stream, _)) = listener.accept().await {
                tokio::spawn(serving.clone().answer(stream));
            }
        });
        Ok(embedder)
    }

    pub fn service(&self) -> EmbeddingService {
        EmbeddingService::new(&EmbeddingConfig {
            enabled: true,
            url: self.url.clone(),
            model: "test-model".to_owned(),
            ..Default::default()
        })
    }

    pub fn reply(&self, text: &str, reply: Reply) {
        let mut rules = lock(&self.rules);
        rules.retain(|(rule, _)| rule != text);
        rules.push((text.to_owned(), reply));
    }

    pub fn release(&self) {
        self.released.send_replace(true);
    }

    pub fn asked(&self) -> Vec<String> {
        self.asked.borrow().clone()
    }

    pub async fn wait_until_asked(&self, text: &str) -> anyhow::Result<()> {
        let mut asked = self.asked.subscribe();
        let seen = asked.wait_for(|texts| texts.iter().any(|asked| asked.contains(text)));
        tokio::time::timeout(std::time::Duration::from_secs(5), seen).await??;
        Ok(())
    }

    fn reply_to(&self, text: &str) -> Reply {
        lock(&self.rules)
            .iter()
            .rev()
            .find(|(rule, _)| text.contains(rule.as_str()))
            .map_or(Reply::Vector, |(_, reply)| *reply)
    }

    async fn answer(self, mut stream: TcpStream) -> std::io::Result<()> {
        let body = request_body(&mut stream).await?;
        let text = body["input"][0].as_str().unwrap_or_default().to_owned();
        let reply = self.reply_to(&text);
        self.asked.send_modify(|asked| asked.push(text));
        if reply == Reply::Hold {
            let mut released = self.released.subscribe();
            if released.wait_for(|released| *released).await.is_err() {
                return Ok(());
            }
        }
        let (status, body) = match reply {
            Reply::Status(status) => (status, "told to fail".to_owned()),
            Reply::Vector | Reply::Hold => {
                let vector = json!({"data": [{"embedding": unit_vec(0)}]});
                (200, vector.to_string())
            }
        };
        let head = format!(
            "HTTP/1.1 {status} Told\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            body.len()
        );
        stream.write_all(head.as_bytes()).await?;
        stream.write_all(body.as_bytes()).await?;
        stream.shutdown().await
    }
}

async fn request_body(stream: &mut TcpStream) -> std::io::Result<Value> {
    let mut read = Vec::new();
    loop {
        let text = String::from_utf8_lossy(&read);
        if let Some((head, body)) = text.split_once("\r\n\r\n") {
            let length = head
                .lines()
                .filter_map(|line| line.split_once(':'))
                .find(|(name, _)| name.eq_ignore_ascii_case("content-length"))
                .and_then(|(_, value)| value.trim().parse::<usize>().ok())
                .unwrap_or_default();
            if body.len() >= length {
                return Ok(serde_json::from_str(body).unwrap_or_default());
            }
        }
        if stream.read_buf(&mut read).await? == 0 {
            return Ok(Value::Null);
        }
    }
}
