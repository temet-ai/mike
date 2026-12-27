use chrono::{DateTime, Duration, Utc};
use serde_json::{Value, json};

use super::{KeptBackDue, Seen, TEXT_CHANGED};
use crate::lesson_receipts::moment::Vocabulary;
use crate::lesson_receipts::obligation::read;
use crate::lesson_receipts::settle::{Call, Window};
use crate::lesson_receipts::sweep::sweep;
use crate::lesson_receipts::sweep_tests::bash;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::supplied_items::tests::Fixture;

const MOMENT: &str = "Before deploying, read the log.";

pub(crate) async fn hold(
    persist: &PersistHandle,
    request: i64,
    (text, different): (&str, Value),
) -> anyhow::Result<(i64, i64)> {
    Ok(sqlx::query_as(include_str!("hold_for_tests.sql"))
        .bind(request)
        .bind(text)
        .bind(different)
        .fetch_one(persist.pool())
        .await?)
}

pub(crate) async fn read_as(
    persist: &PersistHandle,
    item: i64,
    (applied, both_ways): (bool, bool),
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO decisions.lesson_candidate_receipts
                (item_id, revision, lesson_id, lesson_revision, session_id, request_id, applicable, both_ways,
                 source, source_key, available_at, recorded_at, checked_at)
         SELECT h.item_id, 1, h.lesson_id, h.lesson_revision, h.session_id, h.request_id, $2, $3,
                'lesson_moment_v2', 'turn:' || h.turn_id, now(), now(), now()
           FROM (SELECT * FROM decisions.lesson_holds
                  UNION ALL
                 SELECT * FROM decisions.past_lesson_holds) h
          WHERE h.item_id = $1",
    )
    .bind(item)
    .bind(applied)
    .bind(both_ways)
    .execute(persist.pool())
    .await?;
    Ok(())
}

fn due(closed: bool) -> KeptBackDue {
    KeptBackDue {
        item_id: 1,
        lesson_id: 2,
        lesson_revision: 1,
        session_id: 3,
        request_id: 4,
        agent: None,
        turn_id: 5,
        turns: vec![5],
        began_at: DateTime::<Utc>::UNIX_EPOCH,
        closed,
        closed_at: DateTime::<Utc>::UNIX_EPOCH,
        text: Some(MOMENT.to_owned()),
        unfinished: 0,
    }
}

fn window(moment_seen: Option<bool>, command: Option<&str>) -> Window {
    let call = |command: &str| Call {
        use_id: 9,
        request_id: 4,
        at: DateTime::<Utc>::UNIX_EPOCH,
        tool: "Bash".to_owned(),
        command: Some(command.to_owned()),
        slug: None,
        failed: None,
        before: false,
    };
    Window {
        turn_id: 5,
        exposed_at: Some(DateTime::<Utc>::UNIX_EPOCH),
        calls: command.map(call).into_iter().collect(),
        moment_seen,
        ..Window::default()
    }
}

fn seen(closed: bool, window: &Window) -> Seen {
    due(closed).seen(Some(&read(MOMENT, &Vocabulary::default())), window)
}

#[test]
fn a_kept_back_lesson_applied_when_its_moment_came_and_not_when_it_came_nowhere() {
    let came = seen(true, &window(Some(true), Some("scripts/deploy --all")));
    assert_eq!((came.applicable, came.unsettled), (Some(true), None));
    assert_eq!(came.source_key, "tool:9");

    let absent = seen(true, &window(Some(false), None));
    assert_eq!((absent.applicable, absent.unsettled), (Some(false), None));
    assert_eq!(absent.source_key, "turn:5");
    assert_eq!((came.both_ways, absent.both_ways), (Some(true), Some(true)));
}

#[test]
fn a_kept_back_lesson_is_unknown_and_never_a_no_when_something_is_missing() {
    let whole = window(Some(false), None);
    let gaps = Window {
        unfinished_requests: 1,
        ..whole.clone()
    };
    let unclear = seen(true, &window(Some(true), None));
    let open = seen(false, &whole);
    let changed = due(true).seen(None, &whole);
    for (found, why) in [
        (seen(true, &gaps), "no_capture"),
        (unclear, "opportunity_unclear"),
        (open, "no_capture"),
        (changed, TEXT_CHANGED),
    ] {
        assert_eq!((found.applicable, found.unsettled), (None, Some(why)));
    }
}

type Read = (Option<bool>, Option<String>, i32);

async fn receipt(f: &Fixture, item: i64) -> anyhow::Result<Option<Read>> {
    Ok(sqlx::query_as(
        "SELECT applicable, unsettled, revision FROM decisions.lesson_candidate_receipts
          WHERE item_id = $1",
    )
    .bind(item)
    .fetch_optional(f.handle.pool())
    .await?)
}

async fn is_a_hold(f: &Fixture, item: i64) -> anyhow::Result<bool> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM decisions.lesson_holds WHERE item_id = $1)",
    )
    .bind(item)
    .fetch_one(f.handle.pool())
    .await?)
}

const UNSURE: [(&str, &str); 9] = [
    ("it was sent", r#"{"action": "sent"}"#),
    (
        "no answer came in time",
        r#"{"action": "no_answer", "outcome": "timeout"}"#,
    ),
    (
        "a held lesson of a failed attempt",
        r#"{"outcome": "timeout"}"#,
    ),
    ("nothing says what became of it", r#"{"effect": false}"#),
    (
        "another attempt answered too",
        r#"{"second_attempt": true}"#,
    ),
    (
        "it was left out before the question",
        r#"{"left_out_by": "match_floor"}"#,
    ),
    (
        "something else decided",
        r#"{"overridden_by": "let_through"}"#,
    ),
    ("which words is not known", r#"{"revision": ""}"#),
    ("which request is not known", r#"{"linked": false}"#),
];

#[tokio::test]
async fn sweep_reads_only_sure_holds_and_corrects_itself_when_the_work_is_read_again()
-> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let first = f.requests[0];
    let (held, _) = hold(&f.handle, first, (MOMENT, json!({}))).await?;
    let (waiting, _) = hold(&f.handle, first, (MOMENT, json!({"action": "not_yet"}))).await?;
    let (vague, _) = hold(&f.handle, first, ("Keep answers short.", json!({}))).await?;
    let mut unsure = Vec::new();
    for (why, different) in UNSURE {
        let (item, _) = hold(&f.handle, first, (MOMENT, serde_json::from_str(different)?)).await?;
        unsure.push((why, item));
    }

    assert_eq!(
        sweep(&f.handle, Utc::now()).await?.kept_back,
        0,
        "too early"
    );
    let now = Utc::now() + Duration::hours(1);
    assert_eq!(sweep(&f.handle, now).await?.kept_back, 3);
    let no = Some((Some(false), None, 1));
    assert_eq!(receipt(&f, held).await?, no);
    assert_eq!(receipt(&f, waiting).await?, no);
    let nothing = Some((None, Some("no_checkable_action".to_owned()), 1));
    assert_eq!(receipt(&f, vague).await?, nothing);
    for (why, item) in unsure {
        assert!(!is_a_hold(&f, item).await?, "{why}");
        assert_eq!(receipt(&f, item).await?, None, "{why}");
    }
    let again = now + Duration::hours(1);
    assert_eq!(sweep(&f.handle, again).await?.kept_back, 0, "read once");

    bash(&f, first, "scripts/deploy --all").await?;
    sqlx::query("UPDATE memory.turn_facts SET built_at = $1")
        .bind(again + Duration::minutes(1))
        .execute(f.handle.pool())
        .await?;
    sweep(&f.handle, again + Duration::hours(1)).await?;
    assert_eq!(receipt(&f, held).await?, Some((Some(true), None, 2)));
    f._db.cleanup().await
}

#[tokio::test]
async fn a_delivery_that_is_reported_later_makes_it_no_hold() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let (first, later) = (f.requests[0], f.requests[1]);
    let (given, lesson) = hold(&f.handle, first, (MOMENT, json!({}))).await?;
    let (kept, other) = hold(&f.handle, first, (MOMENT, json!({}))).await?;
    assert!(is_a_hold(&f, given).await?);
    assert!(is_a_hold(&f, kept).await?);
    sqlx::query(
        "INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, route, item_text)
         SELECT r.session_id, r.id, 'lesson', given.lesson, 'tether', $3
           FROM unnest($1::bigint[], $2::bigint[]) AS given(request, lesson)
           JOIN requests.requests r ON r.id = given.request",
    )
    .bind([first, later])
    .bind([lesson, other])
    .bind(MOMENT)
    .execute(f.handle.pool())
    .await?;
    assert!(!is_a_hold(&f, given).await?, "it came in the same window");
    assert!(is_a_hold(&f, kept).await?, "it came with the next message");
    Ok(())
}
