use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;
use reqwest::StatusCode;
use serde_json::{Value, json};

use super::{Harness, RUN, WORKER, id, report_body};
use crate::store::persistence::launch::NewLaunch;

const EARLIER: usize = 30;
const ANSWER_LIMIT: usize = 4_000;

async fn earlier_commands(h: &Harness) -> anyhow::Result<()> {
    let mut launch = NewLaunch::new("none", &h.def.repo);
    launch.session_uuid = Some(id(WORKER));
    launch.run_id = Some(RUN.into());
    launch.seat = Some("db-dev-P1".into());
    h.persist.launch().insert_launch(&launch).await?;
    let project = h.persist.sentinel_project_id().await?;
    let session = h
        .persist
        .resolve_session_db_id(&id(WORKER).to_string())
        .await?
        .ok_or_else(|| anyhow::anyhow!("the worker has no session row"))?;
    let inserted = sqlx::query(
        "WITH asked AS (
             INSERT INTO requests.requests (
                 session_id, project_id, method_id, path, is_streaming, message_count,
                 is_tool_loop, status_id, params, last_user_message, human_prompt,
                 turn_type_id, turn_origin_id, created_at, completed_at)
             SELECT $1, $2, rm.id, '/v1/messages', false, 0, false, rs.id, '{}'::jsonb, '', '',
                    rtt.id, rto.id, NOW(), NOW()
               FROM requests.methods rm, requests.statuses rs,
                    requests.turn_types rtt, requests.turn_origins rto
              WHERE rm.code = 'POST' AND rs.code = 'complete'
                AND rtt.code = 'user_prompt' AND rto.code = 'primary'
             RETURNING id
         ), answered AS (
             INSERT INTO responses.responses (request_id, response_status, completed_at)
             SELECT id, 200, NOW() FROM asked
         )
         INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id)
         SELECT 'toolu_earlier_' || n, asked.id, n, 'Bash',
                jsonb_build_object('command', 'cargo test case_' || n || repeat(' --long-flag', 400)),
                $1
           FROM asked, generate_series(1, $3::int) AS n",
    )
    .bind(session)
    .bind(project)
    .bind(i32::try_from(EARLIER)?)
    .execute(h.persist.pool())
    .await?;
    anyhow::ensure!(inserted.rows_affected() == EARLIER as u64);
    Ok(())
}

impl Harness {
    pub(super) async fn stored_report(&self, answer: &Value) -> anyhow::Result<Value> {
        let note = answer["note"].as_str().unwrap_or_default();
        let rows = self.persist.fleet().fleet_note_rows(RUN).await?;
        rows.into_iter()
            .find(|row| row.note_uuid.to_string() == note)
            .map(|row| row.data)
            .ok_or_else(|| anyhow::anyhow!("no such note in the run: {answer}"))
    }
}

#[tokio::test]
async fn a_report_after_thirty_commands_is_answered_in_under_4000_characters() -> anyhow::Result<()>
{
    let Some(h) = Harness::boot().await? else {
        return Ok(());
    };
    h.committed(&h.head.clone()).await?;
    earlier_commands(&h).await?;
    let open: Vec<String> = (0..12)
        .map(|n| {
            format!(
                "C1 part {n}: {}",
                "the \"live\" figure is not in yet ".repeat(40)
            )
        })
        .collect();
    let mut body = report_body(WORKER, &h.head);
    body["unestablished"] = json!(open);
    let (code, answer) = h.post("report", body).await?;
    assert_eq!(code, StatusCode::OK, "{answer}");

    let shown = serde_json::to_string_pretty(&json!({"report": answer}))?;
    let size = shown.chars().count();
    assert!(size < ANSWER_LIMIT, "{size} characters: {shown}");
    assert_eq!(answer["status"], "sent to the acceptance seat", "{shown}");
    assert_eq!(answer["earlier_commands"], EARLIER, "{shown}");
    assert_eq!(answer["refused"], json!([]), "{shown}");
    let first = answer["unestablished"][0].as_str().unwrap_or_default();
    assert!(
        first.starts_with("C1 part 0: the \"live\" figure"),
        "{shown}"
    );
    assert_eq!(answer["unestablished_total"], open.len(), "{shown}");
    assert_eq!(answer["shortened"], true, "{shown}");
    assert!(!shown.contains("--long-flag"), "{shown}");

    let kept = h.stored_report(&answer).await?;
    assert_eq!(kept["unestablished"], json!(open));
    let receipts = kept["proof"]["receipts"]
        .as_array()
        .ok_or_else(|| anyhow::anyhow!("the note keeps no receipts: {kept}"))?;
    assert_eq!(receipts.len(), EARLIER);
    assert!(
        receipts
            .iter()
            .all(|r| r["command"].as_str().is_some_and(|c| c.len() > 4_000))
    );
    h.cleanup().await
}

#[tokio::test]
async fn recorded_commands_are_read_a_page_at_a_time_with_each_command_cut_to_the_asked_length()
-> anyhow::Result<()> {
    let Some(h) = Harness::boot().await? else {
        return Ok(());
    };
    earlier_commands(&h).await?;
    let read = |query: &'static str| {
        let request = h.client.get(format!("{}/results?{query}", h.base));
        async move {
            let answer: Value = request.send().await?.error_for_status()?.json().await?;
            answer["results"]
                .as_array()
                .cloned()
                .ok_or_else(|| anyhow::anyhow!("no results: {answer}"))
        }
    };
    let first = read("limit=20&command_chars=24&include_output=true").await?;
    let second = read("limit=20&offset=20&command_chars=24&include_output=true").await?;
    assert_eq!((first.len(), second.len()), (20, EARLIER - 20));
    let seen: std::collections::BTreeSet<i64> = first
        .iter()
        .chain(&second)
        .filter_map(|row| row["use_id"].as_i64())
        .collect();
    assert_eq!(seen.len(), EARLIER, "a command is on two pages");
    assert_eq!(first[0]["command"], "cargo test case_30 --lon");
    assert_eq!(first[0]["command_truncated"], true);

    let whole = read("limit=1&command=case_30").await?;
    let command = whole[0]["command"].as_str().unwrap_or_default();
    assert!(command.len() > 4_000, "{command}");
    assert!(whole[0].get("command_truncated").is_none());
    h.cleanup().await
}
