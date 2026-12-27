use std::collections::BTreeMap;

use chrono::{DateTime, SecondsFormat, Utc};
use serde_json::{Value, json};
use uuid::Uuid;

use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::test_support::seed_session_turns;

pub(super) const TEXT: &str = "Before pushing, run `scripts/check`.";
pub(super) const PROVEN: usize = 0;
pub(super) const FAILED: usize = 1;
pub(super) const UNCHECKED: usize = 2;
const TURNS: usize = 3;

pub(super) struct Drawn {
    turn: usize,
    seen: Value,
}

pub(super) struct Given<'a> {
    pub(super) turn: usize,
    pub(super) lesson: i64,
    pub(super) text: &'a str,
    pub(super) says: &'a str,
    pub(super) action: &'a str,
}

pub(super) const fn turn_in(session: usize, turn: usize) -> usize {
    session * TURNS + turn
}

fn drawn(turn: usize, given: bool, changed: Value) -> Drawn {
    let mut seen = json!({
        "text": TEXT, "stage": "model", "drawn": given, "delivered": given, "orders": true, "bans": false,
        "did": true, "came_up": true, "worked": true, "did_before": false, "told": false,
        "reached_otherwise": false,
    });
    if let (Some(seen), Value::Object(changed)) = (seen.as_object_mut(), changed) {
        seen.extend(changed);
    }
    Drawn { turn, seen }
}

pub(super) fn held(turn: usize, changed: Value) -> Drawn {
    drawn(turn, false, changed)
}

pub(super) fn sent(turn: usize, changed: Value) -> Drawn {
    drawn(turn, true, changed)
}

pub(super) fn held_at(turn: usize, at: DateTime<Utc>) -> Drawn {
    let at = at.to_rfc3339_opts(SecondsFormat::Micros, true);
    held(turn, json!({ "at": at }))
}

pub(super) fn compared(turn: usize, given: bool, reached: bool) -> Drawn {
    let unnamed = json!({
        "stage": "model_need", "censored": "nothing_to_check", "orders": false, "did": null,
        "worked": null, "reached_otherwise": reached,
    });
    drawn(turn, given, unnamed)
}

pub(super) async fn project(f: &Fixture) -> anyhow::Result<i64> {
    Ok(
        sqlx::query_scalar("SELECT project_id FROM memory.lessons WHERE id = $1")
            .bind(f.lessons[0])
            .fetch_one(f.handle.pool())
            .await?,
    )
}

async fn more_sessions(f: &Fixture, count: usize) -> anyhow::Result<Vec<i64>> {
    let project = project(f).await?;
    let sessions: Vec<Uuid> = std::iter::repeat_with(Uuid::new_v4).take(count).collect();
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         SELECT unnest($1::uuid[]), $2, now(), now()",
    )
    .bind(&sessions)
    .bind(project)
    .execute(f.handle.pool())
    .await?;
    let turns = i64::try_from(TURNS)?;
    for session in &sessions {
        seed_session_turns(f.handle.pool(), &session.to_string(), project, turns).await?;
    }
    let mut requests: Vec<i64> = sqlx::query_scalar(
        "UPDATE requests.requests r SET operator_turn_id = t.id
           FROM memory.operator_turns t JOIN sessions.sessions s ON s.id = t.session_id
          WHERE t.start_request_id = r.id AND s.session_uuid = ANY($1)
         RETURNING r.id",
    )
    .bind(&sessions)
    .fetch_all(f.handle.pool())
    .await?;
    requests.sort_unstable();
    sqlx::query(
        "INSERT INTO memory.turn_facts
                (operator_turn_id, session_id, builder_version, built_at, max_request_id, prompt_kind,
                 prompt_kind_at_close, next_state, next_state_at_close, text_chars, text_cut_at, aborted,
                 interrupted, close_cause, ended_on, ended_on_version)
         SELECT t.id, t.session_id, 'test', now(), t.start_request_id, 'genuine', 'genuine',
                'none_session_settled', 'none_session_settled', 0, 0, false, false, 'next_prompt',
                'none', 'test'
           FROM memory.operator_turns t WHERE t.start_request_id = ANY($1)",
    )
    .bind(&requests)
    .execute(f.handle.pool())
    .await?;
    Ok(requests)
}

pub(super) async fn worked() -> anyhow::Result<Fixture> {
    worked_in(1).await
}

pub(super) async fn worked_in(sessions: usize) -> anyhow::Result<Fixture> {
    let mut f = Fixture::shared().await?;
    if sessions > 1 {
        let more = more_sessions(&f, sessions - 1).await?;
        f.requests.extend(more);
    }
    anyhow::ensure!(f.requests.len() == sessions * TURNS, "{:?}", f.requests);
    sqlx::query("UPDATE requests.requests SET model = 'Example-Model-9[1m]' WHERE id = ANY($1)")
        .bind(&f.requests)
        .execute(f.handle.pool())
        .await?;
    let each = |turn: usize| -> Vec<i64> {
        let from_turn = f.requests.iter().skip(turn);
        from_turn.step_by(TURNS).copied().collect()
    };
    sqlx::query(
        "UPDATE memory.turn_facts f
            SET last_change_use_id = 1, last_change_at = now() - interval '1 minute',
                checks_run = jsonb_build_array(
                    jsonb_build_object('at', now() - interval '2 minutes', 'exit_code', 1 - ran.code),
                    jsonb_build_object('at', now(), 'exit_code', ran.code))
           FROM (SELECT unnest($1::bigint[]), 0
                  UNION ALL
                 SELECT unnest($2::bigint[]), 1) ran(request_id, code)
           JOIN memory.operator_turns t ON t.start_request_id = ran.request_id
          WHERE f.operator_turn_id = t.id",
    )
    .bind(each(PROVEN))
    .bind(each(FAILED))
    .execute(f.handle.pool())
    .await?;
    Ok(f)
}

pub(super) async fn end_in_the_first_turn(f: &Fixture) -> anyhow::Result<()> {
    let (last, first): (Vec<i64>, Vec<i64>) = f
        .requests
        .chunks(TURNS)
        .map(|requests| (requests[UNCHECKED], requests[PROVEN]))
        .unzip();
    sqlx::query(
        "UPDATE requests.requests later SET operator_turn_id = earlier.operator_turn_id
           FROM unnest($1::bigint[], $2::bigint[]) pair(later_id, earlier_id)
           JOIN requests.requests earlier ON earlier.id = pair.earlier_id
          WHERE later.id = pair.later_id",
    )
    .bind(last)
    .bind(first)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

pub(super) async fn lessons(f: &Fixture, texts: &[&str]) -> anyhow::Result<Vec<i64>> {
    let mut ids: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id, created_at)
         SELECT l.project_id, l.kind_id, said.text, l.stage_id, now() - interval '1 day'
           FROM memory.lessons l
          CROSS JOIN jsonb_array_elements_text($2) WITH ORDINALITY said(text, place)
          WHERE l.id = $1
          ORDER BY said.place
         RETURNING id",
    )
    .bind(f.lessons[0])
    .bind(json!(texts))
    .fetch_all(f.handle.pool())
    .await?;
    ids.sort_unstable();
    Ok(ids)
}

pub(super) async fn copy_of(f: &Fixture, original: i64, text: &str) -> anyhow::Result<i64> {
    let copy = lessons(f, &[text]).await?[0];
    sqlx::query(
        "UPDATE memory.lessons
            SET duplicate_of_id = $2, archived_reason_id = 1, archived_at = now(), stage_id = 4
          WHERE id = $1",
    )
    .bind(copy)
    .bind(original)
    .execute(f.handle.pool())
    .await?;
    Ok(copy)
}

pub(super) async fn draws(f: &Fixture, cases: &[Drawn]) -> anyhow::Result<Vec<i64>> {
    let texts: Vec<&str> = cases
        .iter()
        .filter_map(|case| case.seen["text"].as_str())
        .collect();
    let lessons = lessons(f, &texts).await?;
    let mut rows = Vec::new();
    for (case, lesson) in cases.iter().zip(&lessons) {
        let mut row = case.seen.clone();
        row["lesson_id"] = json!(lesson);
        row["request_id"] = json!(f.requests[case.turn]);
        rows.push(row);
    }
    let written = sqlx::query(
        "WITH seen AS (
             SELECT * FROM jsonb_to_recordset($1) AS s(
                 lesson_id bigint, request_id bigint, drawn boolean, at timestamptz, stage text,
                 censored text, orders boolean, bans boolean, did boolean, broke boolean, came_up boolean,
                 worked boolean, did_before boolean, told boolean, delivered boolean,
                 reached_otherwise boolean)),
         draw AS (
             INSERT INTO decisions.lesson_draws
                    (attempt_id, lesson_id, session_id, lesson_revision, context_id, stage, chance, drawn,
                     drawn_at)
             SELECT gen_random_uuid(), seen.lesson_id, r.session_id, 1, 1, seen.stage, 0.5, seen.drawn,
                    coalesce(seen.at, now())
               FROM seen JOIN requests.requests r ON r.id = seen.request_id
             RETURNING id, lesson_id, drawn_at)
         INSERT INTO decisions.lesson_draw_outcomes
                (draw_id, revision, censored, orders, bans, names_moment, request_id, began_at, closed_at,
                 did, action_succeeded, broke, came_up, did_before, told, delivered, reached_otherwise,
                 available_at, recorded_at, checked_at)
         SELECT draw.id, 3, seen.censored, seen.orders, seen.bans, true, seen.request_id, draw.drawn_at,
                draw.drawn_at, seen.did, seen.worked, seen.broke, seen.came_up, seen.did_before, seen.told,
                seen.delivered, seen.reached_otherwise, draw.drawn_at, draw.drawn_at, now()
           FROM draw JOIN seen ON seen.lesson_id = draw.lesson_id",
    )
    .bind(Value::Array(rows))
    .execute(f.handle.pool())
    .await?;
    let written = usize::try_from(written.rows_affected())?;
    anyhow::ensure!(written == cases.len(), "{written} draws were written");
    Ok(lessons)
}

pub(super) async fn supplied(
    f: &Fixture,
    turn: usize,
    lesson: i64,
    text: &str,
    minutes: i32,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, route, item_text, supplied_at)
         SELECT session_id, id, 'lesson', $2, 'tether', $3, now() + make_interval(mins => $4)
           FROM requests.requests WHERE id = $1
         RETURNING id",
    )
    .bind(f.requests[turn])
    .bind(lesson)
    .bind(text)
    .bind(minutes)
    .fetch_one(f.handle.pool())
    .await?)
}

pub(super) async fn receipts(
    f: &Fixture,
    cases: &[Given<'_>],
) -> anyhow::Result<BTreeMap<i64, i64>> {
    let mut rows = Vec::new();
    for case in cases {
        rows.push(json!({
            "request_id": f.requests[case.turn], "lesson_id": case.lesson, "item_text": case.text,
            "says": case.says, "action": case.action,
        }));
    }
    let items: Vec<(i64, i64)> = sqlx::query_as(
        "WITH said AS (
             SELECT s.*, s.says IN ('already_doing', 'no_checkable_action') AS unsettled
               FROM jsonb_to_recordset($1) AS s(
                    request_id bigint, lesson_id bigint, item_text text, says text, action text)),
         item AS (
             INSERT INTO memory.supplied_items
                    (session_id, request_id, item_kind, lesson_id, route, item_text)
             SELECT r.session_id, r.id, 'lesson', said.lesson_id, 'tether', said.item_text
               FROM said JOIN requests.requests r ON r.id = said.request_id
             RETURNING id, lesson_id),
         receipt AS (
             INSERT INTO decisions.lesson_receipts
                    (supplied_item_id, revision, verdict, unsettled, available_at, writer, source,
                     source_key, exposed_at, before_supply, action_failed, evidence)
             SELECT item.id, 1, CASE WHEN NOT said.unsettled THEN said.says END,
                    CASE WHEN said.unsettled THEN said.says END, now(), 'session', 'lesson_action_v1',
                    'tool:1', now() - interval '10 minutes', said.says = 'already_doing', false,
                    jsonb_build_object('action', said.action)
               FROM item JOIN said ON said.lesson_id = item.lesson_id)
         SELECT lesson_id, id FROM item",
    )
    .bind(Value::Array(rows))
    .fetch_all(f.handle.pool())
    .await?;
    let items: BTreeMap<i64, i64> = items.into_iter().collect();
    anyhow::ensure!(items.len() == cases.len(), "one receipt a lesson");
    Ok(items)
}

pub(super) async fn calls(f: &Fixture, made: &[(usize, &str, bool)]) -> anyhow::Result<()> {
    let mut rows = Vec::new();
    for (turn, command, failed) in made {
        rows.push(json!({"request_id": f.requests[*turn], "command": command, "failed": failed}));
    }
    let written = sqlx::query(
        "WITH made AS (
             SELECT c.request_id, r.session_id, c.command, c.failed,
                    row_number() OVER (PARTITION BY c.request_id ORDER BY c.place) - 1 AS ord
               FROM ROWS FROM (jsonb_to_recordset($1) AS (request_id bigint, command text, failed boolean))
                    WITH ORDINALITY c(request_id, command, failed, place)
               JOIN requests.requests r ON r.id = c.request_id),
         used AS (
             INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id)
             SELECT 'toolu_' || gen_random_uuid(), request_id, ord, 'Bash',
                    jsonb_build_object('command', command), session_id
               FROM made
             RETURNING id, request_id, session_id, ord)
         INSERT INTO tools.results
                (request_id, tool_use_id, ord, is_error, content, content_sha256, content_bytes, session_id)
         SELECT used.request_id, used.id, used.ord, made.failed, '\"done\"', 'sha', 4, used.session_id
           FROM used JOIN made ON made.request_id = used.request_id AND made.ord = used.ord",
    )
    .bind(Value::Array(rows))
    .execute(f.handle.pool())
    .await?;
    let written = usize::try_from(written.rows_affected())?;
    anyhow::ensure!(written == made.len(), "{written} calls were written");
    Ok(())
}

pub(super) async fn placed(
    f: &Fixture,
    beside: &[(i64, Option<&str>, &str)],
) -> anyhow::Result<()> {
    let mut rows = Vec::new();
    for (lesson, home, file) in beside {
        rows.push(json!({"lesson_id": lesson, "home": home, "file": file}));
    }
    let written = sqlx::query(
        "UPDATE memory.lessons l
            SET placement_id = place.id, placed_at = CASE WHEN said.home IS NOT NULL THEN now() END,
                placement_covered_by = said.file
           FROM jsonb_to_recordset($1) AS said(lesson_id bigint, home text, file text)
           LEFT JOIN memory.lesson_placements place ON place.code = said.home
          WHERE l.id = said.lesson_id",
    )
    .bind(Value::Array(rows))
    .execute(f.handle.pool())
    .await?;
    let written = usize::try_from(written.rows_affected())?;
    anyhow::ensure!(written == beside.len(), "{written} lessons were placed");
    Ok(())
}

pub(super) async fn rules_file(f: &Fixture, turn: usize, lessons: &[i64]) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.standing_lessons_seen (session_id, first_request_id, lesson_ids, seen_at)
         SELECT session_id, id, $2, now() - interval '20 minutes'
           FROM requests.requests WHERE id = $1",
    )
    .bind(f.requests[turn])
    .bind(lessons)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

pub(super) async fn change(f: &Fixture, sql: &'static str, id: i64) -> anyhow::Result<()> {
    let changed = sqlx::query(sql).bind(id).execute(f.handle.pool()).await?;
    anyhow::ensure!(changed.rows_affected() == 1, "{sql}");
    Ok(())
}
