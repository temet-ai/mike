use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use serde_json::json;

use super::{Basis, Observation, Outcome, read};
use crate::lesson_promotion::STANDING_FILE;
use crate::store::persistence::supplied_items::tests::Fixture;
use crate::store::persistence::test_support::seed_corrections;
use fixture::*;

#[path = "excluded_tests.rs"]
mod excluded;
#[path = "evidence_fixture.rs"]
mod fixture;
#[path = "scope_tests.rs"]
mod scope_tests;

type Found = BTreeMap<i64, Vec<(Basis, Outcome)>>;

fn soon() -> DateTime<Utc> {
    Utc::now() + Duration::hours(1)
}

async fn seen(f: &Fixture, until: DateTime<Utc>) -> anyhow::Result<Vec<Observation>> {
    let project = project(f).await?;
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

fn settled(turn: usize, lesson: i64, says: &str) -> Given<'_> {
    Given {
        turn,
        lesson,
        text: "Before pushing,\nrun `scripts/check`.",
        says,
        action: "scripts/check",
    }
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
    let mut cases = Vec::new();
    let mut expected = Vec::new();
    for (why, turn, changed, wanted) in kept_back {
        cases.push(held(turn, changed));
        expected.push((why, wanted));
    }
    let given = Some((Basis::Sent, Outcome::Did));
    let held_work = Some((Basis::CheckedAbsent, Outcome::Did));
    let given_work = Some((Basis::CheckedGiven, Outcome::Did));
    let failed_work = Some((Basis::CheckedAbsent, Outcome::Missed));
    let lost = json!({"delivered": false});
    for (why, case, wanted) in [
        ("sent", sent(PROVEN, json!({})), given),
        ("sent, never arrived", sent(PROVEN, lost), None),
        (
            "no named action, sent",
            compared(PROVEN, true, false),
            given_work,
        ),
        (
            "no named action, held",
            compared(PROVEN, false, false),
            held_work,
        ),
        (
            "no named action, failed",
            compared(FAILED, false, false),
            failed_work,
        ),
        (
            "no named action or result",
            compared(UNCHECKED, false, false),
            None,
        ),
        (
            "no named action, leaked",
            compared(PROVEN, false, true),
            None,
        ),
    ] {
        cases.push(case);
        expected.push((why, wanted));
    }
    let lessons = draws(&f, &cases).await?;
    let found = found(&f).await?;
    for ((why, wanted), lesson) in expected.into_iter().zip(lessons) {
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
    let cases = [
        TEXT,
        later,
        "Run `scripts/lint`.",
        "Run `scripts/format`.",
        parent_hint,
        TEXT,
    ]
    .map(|text| held(PROVEN, json!({"text": text})));
    let lessons = draws(&f, &cases).await?;
    let [given, after, copied, own, from_parent, _unlinked] = lessons[..] else {
        anyhow::bail!("expected six lessons, got {lessons:?}");
    };
    supplied(&f, PROVEN, given, TEXT, -10).await?;
    supplied(&f, PROVEN, after, later, 10).await?;
    let copy = copy_of(&f, copied, "Run the check before a push.").await?;
    supplied(&f, PROVEN, copy, "Run the check before a push.", -10).await?;
    sqlx::query(
        "UPDATE memory.lessons SET session_id = (SELECT session_id FROM requests.requests WHERE id = $2)
          WHERE id = $1",
    )
    .bind(own)
    .bind(f.requests[PROVEN])
    .execute(f.handle.pool())
    .await?;
    let parents = supplied(&f, PROVEN, from_parent, parent_hint, -10).await?;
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
    let supplied = |outcome| Some((Basis::Supplied, outcome));
    let cases = [
        ("used", PROVEN, "used", supplied(Outcome::Did)),
        ("its last check failed", FAILED, "used", None),
        ("ignored", FAILED, "ignored", supplied(Outcome::Missed)),
        ("not applicable", PROVEN, "not_applicable", None),
        (
            "the same words, not known to be that revision",
            PROVEN,
            "used",
            None,
        ),
        (
            "corrected",
            PROVEN,
            "used",
            supplied(Outcome::DidThenCorrected),
        ),
    ];
    let lessons = lessons(&f, &[TEXT; 6]).await?;
    let given: Vec<Given<'_>> = cases
        .iter()
        .zip(&lessons)
        .map(|((_, turn, says, _), lesson)| settled(*turn, *lesson, says))
        .collect();
    let items = receipts(&f, &given).await?;
    let [.., reworded, corrected] = lessons[..] else {
        anyhow::bail!("expected six lessons, got {lessons:?}");
    };
    for text in ["Run `scripts/check`.", TEXT] {
        sqlx::query("UPDATE memory.lessons SET text = $2 WHERE id = $1")
            .bind(reworded)
            .bind(text)
            .execute(f.handle.pool())
            .await?;
    }
    seed_corrections(f.handle.pool(), &[items[&corrected]]).await?;

    let found = found(&f).await?;
    for ((why, _, _, wanted), lesson) in cases.into_iter().zip(lessons) {
        assert_eq!(only(&found, lesson), wanted, "{why}");
    }
    Ok(())
}

#[tokio::test]
async fn read_earlier_work_counts_only_when_it_worked_and_nothing_named_it() -> anyhow::Result<()> {
    let f = worked_in(4).await?;
    end_in_the_first_turn(&f).await?;
    let alone = "cd /tmp && scripts/alone --all";
    calls(
        &f,
        &[
            (PROVEN, alone, false),
            (PROVEN, "scripts/broken --all", true),
            (PROVEN, "scripts/asked --all", false),
            (PROVEN, "scripts/noted --all", false),
            (PROVEN, "scripts/other", false),
            (turn_in(1, PROVEN), alone, false),
            (turn_in(2, PROVEN), alone, false),
            (turn_in(3, PROVEN), alone, false),
        ],
    )
    .await?;
    sqlx::query(
        "UPDATE memory.operator_turns SET user_prompt = 'Run Scripts/Asked.' WHERE start_request_id = $1",
    )
    .bind(f.requests[PROVEN])
    .execute(f.handle.pool())
    .await?;
    supplied(
        &f,
        PROVEN,
        f.lessons[1],
        "Start with scripts/noted here.",
        -10,
    )
    .await?;

    let earlier = Some((Basis::Earlier, Outcome::Did));
    let cases = [
        ("alone", 0, earlier),
        ("broken", 0, None),
        ("asked", 0, None),
        ("noted", 0, None),
        ("other", 0, None),
        ("alone", 1, None),
        ("alone", 2, earlier),
        ("alone", 3, None),
    ];
    let actions = cases.map(|(script, _, _)| format!("scripts/{script} --all"));
    let texts = actions
        .each_ref()
        .map(|action| format!("Before pushing, run `{action}`."));
    let lessons = lessons(&f, &texts.each_ref().map(String::as_str)).await?;
    let mut given = Vec::new();
    for (at, (_, session, _)) in cases.iter().enumerate() {
        given.push(Given {
            turn: turn_in(*session, UNCHECKED),
            lesson: lessons[at],
            text: &texts[at],
            says: "already_doing",
            action: &actions[at],
        });
    }
    receipts(&f, &given).await?;
    let carried = fixture::lessons(
        &f,
        &[
            "Start with scripts/other here.",
            "Start with Scripts/Alone here.",
        ],
    )
    .await?;
    let [unrelated, named] = carried[..] else {
        anyhow::bail!("expected two lessons, got {carried:?}");
    };
    let beside = [5, 6, 7].map(|at| (lessons[at], Some("memory"), STANDING_FILE));
    placed(&f, &beside).await?;
    rules_file(&f, turn_in(1, UNCHECKED), &[unrelated]).await?;
    rules_file(&f, turn_in(2, PROVEN), &[unrelated]).await?;
    rules_file(&f, turn_in(3, PROVEN), &[named]).await?;

    let found = found(&f).await?;
    for ((script, session, wanted), lesson) in cases.into_iter().zip(lessons) {
        assert_eq!(
            only(&found, lesson),
            wanted,
            "{script} in session {session}"
        );
    }
    Ok(())
}

#[tokio::test]
async fn read_repeated_correction_is_a_loss_on_the_side_the_session_was_on() -> anyhow::Result<()> {
    let f = worked().await?;
    let lessons = lessons(&f, &["Before pushing, run `scripts/lint`.", TEXT]).await?;
    let [without, with] = lessons[..] else {
        anyhow::bail!("expected two lessons, got {lessons:?}");
    };
    supplied(&f, FAILED, with, TEXT, -10).await?;
    sqlx::query(
        "INSERT INTO memory.lesson_proposal_evidence
                (lesson_id, operator_turn_id, finish_check_turn_id, model)
         SELECT said.lesson_id, t.id, t.id, 'test'
           FROM (VALUES ($1::bigint, $2::bigint), ($3::bigint, $4::bigint)) said(lesson_id, request_id)
           JOIN memory.operator_turns t ON t.start_request_id = said.request_id",
    )
    .bind(without)
    .bind(f.requests[PROVEN])
    .bind(with)
    .bind(f.requests[FAILED])
    .execute(f.handle.pool())
    .await?;
    let found = found(&f).await?;
    let lost = Outcome::MissedThenCorrected;
    assert_eq!(only(&found, without), Some((Basis::Withheld, lost)));
    assert_eq!(only(&found, with), Some((Basis::Supplied, lost)));
    Ok(())
}
