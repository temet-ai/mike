use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::{Basis, Observation, Outcome, read};
use crate::lesson_promotion::STANDING_FILE;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::test_support::seed_corrections;

const TEXT: &str = "Before pushing, run `scripts/check`.";
const PROVEN: usize = 0;
const FAILED: usize = 1;
const UNCHECKED: usize = 2;

type Found = BTreeMap<i64, Vec<(Basis, Outcome)>>;

async fn worked() -> anyhow::Result<Fixture> {
    let f = Fixture::shared().await?;
    sqlx::query("UPDATE requests.requests SET model = 'Example-Model-9[1m]' WHERE id = ANY($1)")
        .bind(&f.requests)
        .execute(f.handle.pool())
        .await?;
    sqlx::query(
        "UPDATE memory.turn_facts f
            SET last_change_use_id = 1, last_change_at = now() - interval '1 minute',
                checks_run = jsonb_build_array(
                    jsonb_build_object('at', now() - interval '2 minutes', 'exit_code', 1 - ran.code),
                    jsonb_build_object('at', now(), 'exit_code', ran.code))
           FROM (VALUES ($1::bigint, 0), ($2::bigint, 1)) ran(request_id, code)
           JOIN memory.operator_turns t ON t.start_request_id = ran.request_id
          WHERE f.operator_turn_id = t.id",
    )
    .bind(f.requests[PROVEN])
    .bind(f.requests[FAILED])
    .execute(f.handle.pool())
    .await?;
    Ok(f)
}

async fn lesson(f: &Fixture, text: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id, created_at)
         SELECT project_id, kind_id, $2, stage_id, now() - interval '1 day'
           FROM memory.lessons WHERE id = $1
         RETURNING id",
    )
    .bind(f.lessons[0])
    .bind(text)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn copy_of(f: &Fixture, original: i64, text: &str) -> anyhow::Result<i64> {
    let copy = lesson(f, text).await?;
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

async fn draw(f: &Fixture, turn: usize, drawn: bool, changed: Value) -> anyhow::Result<i64> {
    let mut seen = json!({
        "stage": "model", "orders": true, "bans": false, "did": true, "came_up": true, "worked": true,
        "did_before": false, "told": false, "delivered": drawn, "reached_otherwise": false,
    });
    if let (Some(seen), Value::Object(changed)) = (seen.as_object_mut(), changed) {
        seen.extend(changed);
    }
    let text = seen["text"].as_str().unwrap_or(TEXT);
    let lesson = lesson(f, text).await?;
    sqlx::query(
        "WITH seen AS (
             SELECT * FROM jsonb_to_record($1) AS s(
                 stage text, orders boolean, bans boolean, did boolean, broke boolean, came_up boolean, worked boolean,
                 did_before boolean, told boolean, delivered boolean, reached_otherwise boolean)),
         draw AS (
             INSERT INTO decisions.lesson_draws
                    (attempt_id, lesson_id, session_id, lesson_revision, context_id, stage, chance, drawn)
             SELECT gen_random_uuid(), $2, r.session_id, 1, 1, seen.stage, 0.5, $3
               FROM seen, requests.requests r WHERE r.id = $4
             RETURNING id)
         INSERT INTO decisions.lesson_draw_outcomes
                (draw_id, revision, orders, bans, names_moment, request_id, began_at, closed_at, did, action_succeeded, broke,
                 came_up, did_before, told, delivered, reached_otherwise, available_at, recorded_at,
                 checked_at)
         SELECT draw.id, 3, seen.orders, seen.bans, true, $4, now(), now(), seen.did, seen.worked, seen.broke,
                seen.came_up, seen.did_before, seen.told, seen.delivered, seen.reached_otherwise, now(),
                now(), now()
           FROM draw, seen",
    )
    .bind(seen)
    .bind(lesson)
    .bind(drawn)
    .bind(f.requests[turn])
    .execute(f.handle.pool())
    .await?;
    Ok(lesson)
}

async fn supply(f: &Fixture, turn: usize, lesson: i64, text: &str) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, route, item_text)
         SELECT session_id, id, 'lesson', $2, 'tether', $3 FROM requests.requests WHERE id = $1
         RETURNING id",
    )
    .bind(f.requests[turn])
    .bind(lesson)
    .bind(text)
    .fetch_one(f.handle.pool())
    .await?)
}

async fn moved(f: &Fixture, item: i64, by: Duration) -> anyhow::Result<()> {
    sqlx::query("UPDATE memory.supplied_items SET supplied_at = $2 WHERE id = $1")
        .bind(item)
        .bind(Utc::now() + by)
        .execute(f.handle.pool())
        .await?;
    Ok(())
}

async fn receipt(f: &Fixture, item: i64, says: &str, action: &str) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.lesson_receipts
                (supplied_item_id, revision, verdict, unsettled, available_at, writer, source, source_key,
                 exposed_at, before_supply, action_failed, evidence)
         SELECT $1, 1, CASE WHEN NOT said.unsettled THEN $2 END, CASE WHEN said.unsettled THEN $2 END, now(),
                'session', 'lesson_action_v1', 'tool:1', now() - interval '10 minutes',
                $2 = 'already_doing', false, jsonb_build_object('action', $3::text)
           FROM (SELECT $2::text IN ('already_doing', 'no_checkable_action')) said(unsettled)",
    )
    .bind(item)
    .bind(says)
    .bind(action)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn settled(f: &Fixture, turn: usize, says: &str) -> anyhow::Result<(i64, i64)> {
    let lesson = lesson(f, TEXT).await?;
    let item = supply(f, turn, lesson, "Before pushing,\nrun `scripts/check`.").await?;
    receipt(f, item, says, "scripts/check").await?;
    Ok((lesson, item))
}

async fn change(f: &Fixture, sql: &'static str, id: i64) -> anyhow::Result<()> {
    let changed = sqlx::query(sql).bind(id).execute(f.handle.pool()).await?;
    anyhow::ensure!(changed.rows_affected() == 1, "{sql}");
    Ok(())
}

fn soon() -> DateTime<Utc> {
    Utc::now() + Duration::hours(1)
}

async fn seen(f: &Fixture, until: DateTime<Utc>) -> anyhow::Result<Vec<Observation>> {
    let project: i64 = sqlx::query_scalar("SELECT project_id FROM memory.lessons WHERE id = $1")
        .bind(f.lessons[0])
        .fetch_one(f.handle.pool())
        .await?;
    let mut seen = read(f.handle.pool(), until).await?;
    seen.retain(|observation| observation.project_id == project);
    Ok(seen)
}

async fn found(f: &Fixture) -> anyhow::Result<Found> {
    let mut found = Found::new();
    for observation in seen(f, soon()).await? {
        found
            .entry(observation.lesson_id)
            .or_default()
            .push((observation.basis, observation.outcome));
    }
    Ok(found)
}

fn only(found: &Found, lesson: i64) -> Option<(Basis, Outcome)> {
    match found.get(&lesson).map(Vec::as_slice) {
        Some([one]) => Some(*one),
        _ => None,
    }
}

#[tokio::test]
async fn read_draw_counts_only_a_known_opportunity_with_a_proven_result() -> anyhow::Result<()> {
    let f = worked().await?;
    let did = Some((Basis::Withheld, Outcome::Did));
    let missed = Some((Basis::Withheld, Outcome::Missed));
    let ban = json!({"orders": false, "bans": true, "did": null, "broke": true, "came_up": null});
    let kept_ban = json!({"orders": false, "bans": true, "did": null, "broke": false});
    let ban_unknown = json!({"bans": true, "broke": null});
    let chance_unknown = json!({"did": false, "came_up": null});
    let reach_unknown = json!({"reached_otherwise": null});
    let kept_back = [
        ("held", PROVEN, json!({}), did),
        (
            "chosen",
            PROVEN,
            json!({"stage": "model_need","came_up":null}),
            did,
        ),
        ("failed call", PROVEN, json!({"worked":false}), missed),
        ("missing result", PROVEN, json!({"worked":null}), None),
        ("not done", PROVEN, json!({"did": false}), missed),
        ("not done, unproven", FAILED, json!({"did": false}), missed),
        ("broke a ban", PROVEN, ban, missed),
        ("only kept to a ban", PROVEN, kept_ban, None),
        ("may have broken a ban", PROVEN, ban_unknown, None),
        ("last check failed", FAILED, json!({}), None),
        ("no check ran", UNCHECKED, json!({}), None),
        ("never came up", PROVEN, json!({"came_up": false}), None),
        ("may have come up", PROVEN, chance_unknown, None),
        ("told by the prompt", PROVEN, json!({"told": true}), None),
        ("done before", PROVEN, json!({"did_before": true}), None),
        ("had it", PROVEN, json!({"reached_otherwise": true}), None),
        ("may have had it", PROVEN, reach_unknown, None),
    ];
    let mut expected = Vec::new();
    for (why, turn, changed, wanted) in kept_back {
        expected.push((why, draw(&f, turn, false, changed).await?, wanted));
    }
    let sent = draw(&f, PROVEN, true, json!({})).await?;
    let lost = draw(&f, PROVEN, true, json!({"delivered": false})).await?;
    expected.push(("sent", sent, Some((Basis::Sent, Outcome::Did))));
    expected.push(("sent, never arrived", lost, None));
    let held_work = Some((Basis::CheckedAbsent, Outcome::Did));
    let given_work = Some((Basis::CheckedGiven, Outcome::Did));
    let failed_work = Some((Basis::CheckedAbsent, Outcome::Missed));
    for (case, turn, shown, reached, result) in [
        ("no named action, sent", PROVEN, true, false, given_work),
        ("no named action, held", PROVEN, false, false, held_work),
        ("no named action, failed", FAILED, false, false, failed_work),
        ("no named action or result", UNCHECKED, false, false, None),
        ("no named action, leaked", PROVEN, false, true, None),
    ] {
        expected.push((case, compared(&f, turn, shown, reached).await?, result));
    }
    let found = found(&f).await?;
    for (why, lesson, wanted) in expected {
        assert_eq!(only(&found, lesson), wanted, "{why}");
    }
    Ok(())
}

#[tokio::test]
async fn read_withheld_lesson_that_the_session_knew_from_elsewhere_gives_nothing()
-> anyhow::Result<()> {
    let f = worked().await?;
    let later = "Before pushing, run `scripts/compare`.";
    let parent_hint = "Before pushing, run `scripts/verify`.";
    let given = draw(&f, PROVEN, false, json!({})).await?;
    let after = draw(&f, PROVEN, false, json!({"text":later})).await?;
    let copied = draw(&f, PROVEN, false, json!({"text":"Run `scripts/lint`."})).await?;
    let own = draw(&f, PROVEN, false, json!({"text":"Run `scripts/format`."})).await?;
    let from_parent = draw(&f, PROVEN, false, json!({"text":parent_hint})).await?;
    let unlinked = draw(&f, PROVEN, false, json!({})).await?;
    assert_ne!(unlinked, given);
    let before = Duration::minutes(-10);
    moved(&f, supply(&f, PROVEN, given, TEXT).await?, before).await?;
    moved(&f, supply(&f, PROVEN, after, later).await?, -before).await?;
    let copy = copy_of(&f, copied, "Run the check before a push.").await?;
    moved(
        &f,
        supply(&f, PROVEN, copy, "Run the check before a push.").await?,
        before,
    )
    .await?;
    sqlx::query(
        "UPDATE memory.lessons SET session_id = (SELECT session_id FROM requests.requests WHERE id = $2)
          WHERE id = $1",
    )
    .bind(own)
    .bind(f.requests[PROVEN])
    .execute(f.handle.pool())
    .await?;
    let parents = supply(&f, PROVEN, from_parent, parent_hint).await?;
    moved(&f, parents, before).await?;
    let parent: i64 = sqlx::query_scalar(
        "WITH parent AS (
             INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             SELECT gen_random_uuid(), project_id, now(), now() FROM requests.requests WHERE id = $1
             RETURNING id),
         given AS (
             UPDATE memory.supplied_items SET session_id = parent.id FROM parent
              WHERE supplied_items.id = $2)
         UPDATE sessions.sessions s SET parent_session_id = parent.id, parent_via = 'resume'
           FROM parent, requests.requests r WHERE r.id = $1 AND s.id = r.session_id
         RETURNING parent.id",
    )
    .bind(f.requests[PROVEN])
    .bind(parents)
    .fetch_one(f.handle.pool())
    .await?;

    let seen = seen(&f, soon()).await?;
    let lessons: Vec<i64> = seen.iter().map(|one| one.lesson_id).collect();
    assert_eq!(
        lessons,
        [after],
        "only a supply after the work leaves it unaided"
    );
    assert_eq!(seen[0].family, format!("session:{parent}"));
    Ok(())
}

#[tokio::test]
async fn read_receipt_counts_only_for_the_words_the_lesson_has_now() -> anyhow::Result<()> {
    let f = worked().await?;
    let (used, _) = settled(&f, PROVEN, "used").await?;
    let (unproven, _) = settled(&f, FAILED, "used").await?;
    let (ignored, _) = settled(&f, FAILED, "ignored").await?;
    let (not_applicable, _) = settled(&f, PROVEN, "not_applicable").await?;
    let (reworded, _) = settled(&f, PROVEN, "used").await?;
    let (corrected, item) = settled(&f, PROVEN, "used").await?;
    for text in ["Run `scripts/check`.", TEXT] {
        sqlx::query("UPDATE memory.lessons SET text = $2 WHERE id = $1")
            .bind(reworded)
            .bind(text)
            .execute(f.handle.pool())
            .await?;
    }
    seed_corrections(f.handle.pool(), &[item]).await?;

    let found = found(&f).await?;
    let supplied = |outcome| Some((Basis::Supplied, outcome));
    assert_eq!(only(&found, used), supplied(Outcome::Did));
    assert_eq!(only(&found, unproven), None, "its last check failed");
    assert_eq!(only(&found, ignored), supplied(Outcome::Missed));
    assert_eq!(only(&found, not_applicable), None);
    assert_eq!(
        only(&found, reworded),
        None,
        "the same words, not known to be that revision"
    );
    assert_eq!(only(&found, corrected), supplied(Outcome::DidThenCorrected));
    Ok(())
}

async fn called(f: &Fixture, command: &str, failed: bool) -> anyhow::Result<()> {
    sqlx::query(
        "WITH used AS (
             INSERT INTO tools.uses (wire_tool_use_id, request_id, ord, tool_name, input, session_id)
             SELECT 'toolu_' || gen_random_uuid(), r.id,
                    (SELECT count(*) FROM tools.uses u WHERE u.request_id = r.id), 'Bash',
                    jsonb_build_object('command', $2::text), r.session_id
               FROM requests.requests r WHERE r.id = $1
             RETURNING id, request_id, session_id, ord)
         INSERT INTO tools.results
                (request_id, tool_use_id, ord, is_error, content, content_sha256, content_bytes, session_id)
         SELECT request_id, id, ord, $3, '\"done\"', 'sha', 4, session_id FROM used",
    )
    .bind(f.requests[PROVEN])
    .bind(command)
    .bind(failed)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn read_earlier_work_counts_only_when_it_worked_and_nothing_named_it() -> anyhow::Result<()> {
    let f = worked().await?;
    sqlx::query(
        "UPDATE requests.requests later SET operator_turn_id = earlier.operator_turn_id
                 FROM requests.requests earlier WHERE later.id=$1 AND earlier.id=$2",
    )
    .bind(f.requests[UNCHECKED])
    .bind(f.requests[PROVEN])
    .execute(f.handle.pool())
    .await?;
    called(&f, "cd /tmp && scripts/alone --all", false).await?;
    called(&f, "scripts/broken --all", true).await?;
    called(&f, "scripts/asked --all", false).await?;
    called(&f, "scripts/noted --all", false).await?;
    called(&f, "scripts/other", false).await?;
    sqlx::query(
        "UPDATE memory.operator_turns SET user_prompt = 'Run Scripts/Asked.' WHERE start_request_id = $1",
    )
    .bind(f.requests[PROVEN])
    .execute(f.handle.pool())
    .await?;
    let note = supply(&f, PROVEN, f.lessons[1], "Start with scripts/noted here.").await?;
    moved(&f, note, Duration::minutes(-10)).await?;
    let mut lessons = BTreeMap::new();
    for script in ["alone", "broken", "asked", "noted", "other"] {
        let action = format!("scripts/{script} --all");
        let text = format!("Before pushing, run `{action}`.");
        let lesson = lesson(&f, &text).await?;
        let item = supply(&f, UNCHECKED, lesson, &text).await?;
        receipt(&f, item, "already_doing", &action).await?;
        lessons.insert(script, lesson);
    }

    let found = found(&f).await?;
    let earlier = Some((Basis::Earlier, Outcome::Did));
    assert_eq!(only(&found, lessons["alone"]), earlier);
    for script in ["broken", "asked", "noted", "other"] {
        assert_eq!(only(&found, lessons[script]), None, "{script}");
    }

    let alone = lessons["alone"];
    scope_tests::placed(&f, alone, Some("memory"), STANDING_FILE).await?;
    let named = lesson(&f, "Start with Scripts/Alone here.").await?;
    let unrelated = lesson(&f, "Start with scripts/other here.").await?;
    for (turn, carried, wanted) in [
        (UNCHECKED, unrelated, None),
        (PROVEN, unrelated, earlier),
        (PROVEN, named, None),
    ] {
        scope_tests::rules_file(&f, turn, &[carried]).await?;
        let found = self::found(&f).await?;
        assert_eq!(
            only(&found, alone),
            wanted,
            "{carried} first seen in {turn}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn read_repeated_correction_is_a_loss_on_the_side_the_session_was_on() -> anyhow::Result<()> {
    let f = worked().await?;
    let without = lesson(&f, "Before pushing, run `scripts/lint`.").await?;
    let with = lesson(&f, TEXT).await?;
    moved(
        &f,
        supply(&f, FAILED, with, TEXT).await?,
        Duration::minutes(-10),
    )
    .await?;
    for (lesson, turn) in [(without, PROVEN), (with, FAILED)] {
        sqlx::query(
            "INSERT INTO memory.lesson_proposal_evidence
                    (lesson_id, operator_turn_id, finish_check_turn_id, model)
             SELECT $1, id, id, 'test' FROM memory.operator_turns WHERE start_request_id = $2",
        )
        .bind(lesson)
        .bind(f.requests[turn])
        .execute(f.handle.pool())
        .await?;
    }
    let found = found(&f).await?;
    let lost = Outcome::MissedThenCorrected;
    assert_eq!(only(&found, without), Some((Basis::Withheld, lost)));
    assert_eq!(only(&found, with), Some((Basis::Supplied, lost)));
    Ok(())
}

#[path = "scope_tests.rs"]
mod scope_tests;

async fn compared(f: &Fixture, turn: usize, shown: bool, reached: bool) -> anyhow::Result<i64> {
    let id = draw(
        f,
        turn,
        shown,
        json!({"stage":"model_need","reached_otherwise":reached}),
    )
    .await?;
    change(
        f,
        "UPDATE decisions.lesson_draw_outcomes o SET censored='nothing_to_check',
                orders=false, did=NULL, action_succeeded=NULL
              FROM decisions.lesson_draws d WHERE d.id=o.draw_id AND d.lesson_id=$1",
        id,
    )
    .await?;
    Ok(id)
}
