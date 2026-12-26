use std::process::Stdio;
use std::time::Duration;

use mike::api::fleet::tree::result_view;
use mike::launch::fleet::FleetDefinition;
use mike::launch::fleet::retrospective::Job;
use mike::launch::fleet::retrospective_launch::prompt;
use mike::store::persistence::fleet::{FleetRow, TreeResultRow};
use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader, Lines};
use tokio::process::{ChildStdin, ChildStdout, Command};
use uuid::Uuid;
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, Request, ResponseTemplate};

const AT: &str = "2026-12-25T20:51:24.796218Z";
const FLEET: Uuid = Uuid::from_u128(77);
const PROJECT: &str = "/Users/someone/projects/temet/mike";
const SEATS: usize = 8;
const COMMANDS: usize = 200;
const THREADS: usize = 200;
const TURNS: usize = 20;
const ANSWER_LIMIT: usize = 40_000;
const REPLY_WAIT: Duration = Duration::from_secs(20);
const RUN_CALLS: [&str; 5] = [
    "get_fleet",
    "list_fleet_results",
    "list_session_notes",
    "get_session_overview",
    "work_thread_list",
];

fn seat(n: usize) -> String {
    format!("rust-developer-T{n}")
}

fn session(n: usize) -> Uuid {
    Uuid::from_u128(n as u128 + 1)
}

fn at<T: DeserializeOwned>() -> anyhow::Result<T> {
    Ok(serde_json::from_value(json!(AT))?)
}

fn fleet_row() -> anyhow::Result<FleetRow> {
    Ok(FleetRow {
        id: 1,
        fleet_uuid: FLEET,
        slug: "eight-seats".into(),
        display_path: PROJECT.into(),
        project_id: Some(1),
        location_uuid: None,
        state: "done".into(),
        definition: json!({}),
        missing: json!([]),
        run_id: Some("fleet-eight-seats-1".into()),
        start_report: None,
        created_by: None,
        created_at: at()?,
        updated_at: at()?,
        ready_at: None,
        started_at: at()?,
        finished_at: at()?,
    })
}

fn commands() -> anyhow::Result<Vec<TreeResultRow>> {
    (0..COMMANDS)
        .map(|n| {
            Ok(TreeResultRow {
                use_id: 1_944_000 + n as i64,
                seat: Some(seat(n % SEATS)),
                session_uuid: Some(session(n % SEATS)),
                command: Some(format!(
                    "python3 - <<'E'\n{}",
                    "s = s.replace(\"old\", \"new\")\n".repeat(20 + n * 3)
                )),
                started_at: at()?,
                finished_at: at()?,
                is_error: Some(false),
                content: Some(json!("a long line of output ".repeat(400))),
            })
        })
        .collect()
}

fn note(n: usize, kind: &str, body: &str, data: &Value) -> Value {
    json!({
        "note_uuid": Uuid::from_u128(900 + n as u128),
        "session_uuid": session(n),
        "session_name": format!("{}-{}", seat(n), &session(n).to_string()[..8]),
        "session_role": "rust",
        "kind": kind,
        "title": format!("{kind} of seat {n}: {}", "what it is about ".repeat(6)),
        "body": body,
        "status": null,
        "tags": [format!("fleet:{}", FLEET), format!("task:T{n}")],
        "data": data,
        "created_at": AT,
        "updated_at": AT,
    })
}

fn notes() -> Vec<Value> {
    let receipts = json!({"receipts": vec!["cargo test ".repeat(500); 30]});
    let report = json!({
        "task": "T1", "slice": "the slice", "criteria": ["C1"], "commit": "a".repeat(40),
        "check": "passed", "check_command": "make check", "evidence": [], "proof": receipts,
        "exercised": {"command": "cargo nextest ".repeat(20), "exit": 0, "output_ref": "receipt 3"},
        "tests_changed": vec!["crates/mike/src/a_module/with_a_long_name_tests.rs"; 8],
        "unestablished": vec!["C1: the live figure is not in yet ".repeat(8); 8],
    });
    (0..SEATS)
        .flat_map(|n| {
            [
                note(
                    n,
                    "brief",
                    &"what to do ".repeat(900),
                    &json!({"part": "task"}),
                ),
                note(n, "report", &"what was run ".repeat(12_000), &report),
                note(n, "finding", &"what was found ".repeat(700), &json!({})),
                note(n, "decision", &"why it passed ".repeat(700), &json!({})),
            ]
        })
        .collect()
}

fn asked(request: &Request, name: &str) -> Option<String> {
    request
        .url
        .query_pairs()
        .find(|(key, _)| key == name)
        .map(|(_, value)| value.into_owned())
}

fn number(request: &Request, name: &str, default: usize) -> usize {
    asked(request, name)
        .and_then(|value| value.parse().ok())
        .unwrap_or(default)
}

fn page(request: &Request, rows: Vec<Value>, default: usize) -> Vec<Value> {
    rows.into_iter()
        .skip(number(request, "offset", 0))
        .take(number(request, "limit", default))
        .collect()
}

fn results(request: &Request, commands: &[TreeResultRow]) -> Value {
    let cut = asked(request, "command_chars").and_then(|chars| chars.parse().ok());
    let output = asked(request, "include_output").is_some();
    let rows = commands
        .iter()
        .cloned()
        .map(|row| json!(result_view(row, &[], &[], output).with_command_cut_to(cut)))
        .collect();
    json!({
        "run_id": "fleet-eight-seats-1",
        "paths": [],
        "validity_provenance": "Raw Bash capture",
        "results": page(request, rows, 20),
    })
}

fn project_notes(request: &Request) -> Value {
    let kind = asked(request, "kind");
    let rows: Vec<Value> = notes()
        .into_iter()
        .filter(|note| kind.as_deref().is_none_or(|kind| note["kind"] == kind))
        .collect();
    json!({
        "project_id": 1, "project_path": PROJECT, "limit": 50, "offset": 0,
        "total_count": rows.len(), "notes": page(request, rows, 50),
    })
}

fn threads(request: &Request) -> Value {
    let rows = (0..THREADS)
        .map(|n| {
            json!({
                "slug": format!("a-thread-with-a-usual-name-{n}"), "title": "A thread ".repeat(8),
                "status": "active", "tldr": "where it stands ".repeat(35),
                "next_up": "what is next ".repeat(40), "parse_error": null, "updated_at": AT,
            })
        })
        .collect();
    json!({"threads": page(request, rows, 200), "total": THREADS})
}

fn overview(request: &Request) -> Value {
    let rows = (0..TURNS)
        .map(|n| {
            json!({
                "turn_id": n, "prompt_kind": "operator", "outcome": "unknown",
                "user_prompt": "the mail and the brief ".repeat(500),
                "stop_response": "what the seat said ".repeat(300), "stop_reason": "end_turn",
            })
        })
        .collect();
    json!({"session_id": session(0), "total_turns": TURNS, "turns": page(request, rows, 1_000)})
}

fn inspect_answer(request: &Request, commands: &[TreeResultRow]) -> ResponseTemplate {
    let path = request.url.path();
    let body = if path.ends_with("/results") {
        results(request, commands)
    } else if path.ends_with("/notes") {
        project_notes(request)
    } else if path.ends_with("/work-threads") {
        threads(request)
    } else if path.ends_with("/overview") {
        overview(request)
    } else if path.contains("/fleets/") && asked(request, "view").as_deref() == Some("digest") {
        json!({"tasks": vec![json!({"task": "T1", "state": "passed"}); SEATS], "accepted": true})
    } else {
        return ResponseTemplate::new(404);
    };
    ResponseTemplate::new(200).set_body_json(body)
}

struct Companion {
    child: tokio::process::Child,
    stdin: ChildStdin,
    replies: Lines<BufReader<ChildStdout>>,
}

impl Companion {
    async fn start(inspect: &str) -> anyhow::Result<Self> {
        let mut child = Command::new(crate::mcp_program::mcp_program()?)
            .env("MIKE_INSPECT_URL", inspect)
            .env("MIKE_MCP_PROFILE", "retrospective")
            .env("CLAUDE_CODE_SESSION_ID", session(99).to_string())
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .kill_on_drop(true)
            .spawn()?;
        let (Some(stdin), Some(stdout)) = (child.stdin.take(), child.stdout.take()) else {
            anyhow::bail!("mike-mcp has no pipes");
        };
        let mut companion = Self {
            child,
            stdin,
            replies: BufReader::new(stdout).lines(),
        };
        let hello = json!({
            "protocolVersion": "2025-11-25", "capabilities": {},
            "clientInfo": {"name": "retrospective-reads", "version": "1.0.0"}
        });
        companion.ask("initialize", &hello).await?;
        companion
            .send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))
            .await?;
        Ok(companion)
    }

    async fn send(&mut self, message: &Value) -> anyhow::Result<()> {
        Ok(self
            .stdin
            .write_all(format!("{message}\n").as_bytes())
            .await?)
    }

    async fn ask(&mut self, method: &str, params: &Value) -> anyhow::Result<Value> {
        self.send(&json!({"jsonrpc": "2.0", "id": 1, "method": method, "params": params}))
            .await?;
        let line = tokio::time::timeout(REPLY_WAIT, self.replies.next_line())
            .await??
            .ok_or_else(|| anyhow::anyhow!("mike-mcp ended at {method}"))?;
        Ok(serde_json::from_str(&line)?)
    }

    async fn answer(&mut self, name: &str, arguments: &Value) -> anyhow::Result<String> {
        let params = json!({"name": name, "arguments": arguments});
        let reply = self.ask("tools/call", &params).await?;
        anyhow::ensure!(reply["result"]["isError"] != json!(true), "{name}: {reply}");
        reply["result"]["content"][0]["text"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| anyhow::anyhow!("{name} {arguments}: {reply}"))
    }
}

fn calls_in(text: &str) -> anyhow::Result<Vec<(&str, Value)>> {
    text.lines()
        .filter_map(|line| line.split_once(" {"))
        .filter(|(name, _)| RUN_CALLS.contains(name))
        .map(|(name, rest)| Ok((name, serde_json::from_str(&format!("{{{rest}"))?)))
        .collect()
}

#[tokio::test]
async fn every_call_the_retrospective_is_given_is_answered_in_under_40000_characters()
-> anyhow::Result<()> {
    let inspect = MockServer::start().await;
    let commands = commands()?;
    Mock::given(any())
        .respond_with(move |request: &Request| inspect_answer(request, &commands))
        .mount(&inspect)
        .await;
    let row = fleet_row()?;
    let roster = (0..SEATS)
        .map(|n| json!({"seat": seat(n), "session": session(n)}))
        .collect::<Vec<_>>();
    let job = Job::new("fleet-eight-seats-1", &json!({}), json!(roster));
    let brief = prompt(&row, &FleetDefinition::default(), &job);
    let calls = calls_in(&brief)?;
    for name in RUN_CALLS {
        anyhow::ensure!(
            calls.iter().any(|(called, _)| *called == name),
            "the brief gives no {name} call: {brief}"
        );
    }

    let mut companion = Companion::start(&inspect.uri()).await?;
    for (name, arguments) in calls {
        let answer = companion.answer(name, &arguments).await?;
        let size = answer.chars().count();
        println!("{name}: {size} characters");
        assert!(size < ANSWER_LIMIT, "{name} {arguments}: {size} characters");
        let read: Value = serde_json::from_str(&answer)?;
        assert!(
            read.get("select_unmatched").is_none(),
            "{name} {arguments} selects a field that is not there: {}",
            read["select_unmatched"]
        );
    }
    drop(companion.stdin);
    companion.child.wait().await?;
    Ok(())
}
