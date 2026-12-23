use crate::store::persistence::lessons_repo::LessonsPersist as _;
use chrono::{Duration, Utc};
use uuid::Uuid;

use super::{CarriedCard, NewVerdict, PendingSessions, SuppliedLesson};
use crate::store::persistence::test_support::{
    TestDb, TestDbHandle, acquire_ephemeral_db, seed_project, seed_session_turns,
};
use crate::store::persistence::{PersistError, PersistHandle};

pub fn any_session() -> PendingSessions {
    PendingSessions::of(crate::session_state::actors::EVERY_KIND)
}

pub struct Fixture {
    pub _db: TestDbHandle,
    pub handle: PersistHandle,
    pub session: Uuid,
    pub requests: Vec<i64>,
    pub lessons: Vec<i64>,
}

impl Fixture {
    pub async fn boot() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        Self::on(db).await
    }

    pub async fn shared() -> anyhow::Result<Self> {
        let server = TestDb::bootstrap()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        Self::on(server.acquire().await?).await
    }

    async fn on(db: TestDbHandle) -> anyhow::Result<Self> {
        let handle = db.persist().await?;
        let path = format!("/supplied-items/{}", Uuid::new_v4());
        let project = seed_project(handle.pool(), &path).await?;
        let session = Uuid::new_v4();
        sqlx::query(
            "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
             VALUES ($1, $2, now(), now())",
        )
        .bind(session)
        .bind(project)
        .execute(handle.pool())
        .await?;
        seed_session_turns(handle.pool(), &session.to_string(), project, 3).await?;
        sqlx::query(
            "UPDATE requests.requests r SET operator_turn_id = ot.id
               FROM memory.operator_turns ot JOIN sessions.sessions s ON s.id = ot.session_id
              WHERE ot.start_request_id = r.id AND s.session_uuid = $1",
        )
        .bind(session)
        .execute(handle.pool())
        .await?;
        sqlx::query(
            "INSERT INTO memory.turn_facts
                (operator_turn_id, session_id, builder_version, built_at, max_request_id,
                 prompt_kind, prompt_kind_at_close, next_state, next_state_at_close,
                 text_chars, text_cut_at, aborted, interrupted, close_cause, ended_on,
                 ended_on_version)
             SELECT ot.id, ot.session_id, 'test', now(), ot.start_request_id, 'genuine', 'genuine',
                    'none_session_settled', 'none_session_settled',
                    0, 0, false, false, 'next_prompt', 'none', 'test'
               FROM memory.operator_turns ot JOIN sessions.sessions s ON s.id = ot.session_id
              WHERE s.session_uuid = $1",
        )
        .bind(session)
        .execute(handle.pool())
        .await?;
        let requests: Vec<i64> = sqlx::query_scalar(
            "SELECT r.id FROM requests.requests r JOIN sessions.sessions s ON s.id = r.session_id
              WHERE s.session_uuid = $1 ORDER BY r.id",
        )
        .bind(session)
        .fetch_all(handle.pool())
        .await?;
        let lessons: Vec<i64> = sqlx::query_scalar(
            "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id)
             SELECT $1, k.id, t.text, 2
               FROM memory.lesson_kinds k,
                    (VALUES ('Run the narrow test first'), ('Never stash in a shared tree')) t(text)
              WHERE k.code = 'correction'
             RETURNING id",
        )
        .bind(project)
        .fetch_all(handle.pool())
        .await?;
        Ok(Self {
            _db: db,
            handle,
            session,
            requests,
            lessons,
        })
    }

    pub async fn keeper_supply(&self, hash: &str, carrier: &str) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO memory.keeper_supplies
                 (session_uuid, carrier, arm, resolution, block_hash, card_text, score, chance)
             VALUES ($1, $2, 'keeper', 'one', $3, $4, 2.5, 0.8)",
        )
        .bind(self.session)
        .bind(carrier)
        .bind(hash)
        .bind(format!(
            "<system-reminder source=\"memory-keeper\">\n[keeper:{hash}]\ncard\n</system-reminder>"
        ))
        .execute(self.handle.pool())
        .await?;
        Ok(())
    }
}

pub fn lesson(id: i64, route: &'static str, score: Option<f64>) -> SuppliedLesson {
    SuppliedLesson {
        lesson_id: id,
        route,
        score,
        choice: None,
        supplies: None,
    }
}

fn card(hash: &str, proxy: bool) -> CarriedCard {
    CarriedCard {
        hash: hash.to_owned(),
        copies: 1,
        added_by_proxy: proxy,
    }
}

#[tokio::test]
async fn supplied_items_for_request_lists_lessons_and_cards_with_route_score_and_chance()
-> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let (first, second) = (f.requests[0], f.requests[1]);
    f.keeper_supply("aaaaaaaaaaaa", "tether").await?;
    f.keeper_supply("bbbbbbbbbbbb", "proxy").await?;
    let lessons = [
        lesson(f.lessons[0], "proxy", Some(0.75)),
        lesson(f.lessons[1], "mod", Some(0.4)),
    ];
    assert_eq!(
        f.handle
            .lessons()
            .record_supplied_lessons(first, f.session, &lessons, Default::default())
            .await?,
        2
    );
    let cards = [card("aaaaaaaaaaaa", false), card("bbbbbbbbbbbb", true)];
    assert_eq!(
        f.handle
            .lessons()
            .record_supplied_cards(first, f.session, &cards, Default::default())
            .await?,
        2
    );

    let again = f
        .handle
        .lessons()
        .record_supplied_lessons(second, f.session, &lessons, Default::default())
        .await?;
    assert_eq!(
        again, 1,
        "a mod lesson carried again in history is not a new supply"
    );
    let again = f
        .handle
        .lessons()
        .record_supplied_cards(second, f.session, &cards, Default::default())
        .await?;
    assert_eq!(
        again, 1,
        "a tether card in history is recorded once, a proxy card per request"
    );
    assert_eq!(
        f.handle
            .lessons()
            .record_supplied_cards(second, f.session, &cards, Default::default())
            .await?,
        0,
        "a retry for the same request writes nothing twice"
    );

    let items = f
        .handle
        .lessons()
        .supplied_items_for_request(first, 10, 0)
        .await?;
    assert_eq!(items.len(), 4);
    let tether = items
        .iter()
        .find(|i| i.card_hash.as_deref() == Some("aaaaaaaaaaaa"));
    let tether = tether.ok_or_else(|| anyhow::anyhow!("tether card missing"))?;
    assert_eq!(tether.route, "tether");
    assert_eq!(tether.score, Some(2.5));
    assert_eq!(tether.chance, Some(0.8));
    assert!(tether.item_text.contains("[keeper:aaaaaaaaaaaa]"));
    let proxy_lesson = items.iter().find(|i| i.lesson_id == Some(f.lessons[0]));
    let proxy_lesson = proxy_lesson.ok_or_else(|| anyhow::anyhow!("proxy lesson missing"))?;
    assert_eq!(proxy_lesson.route, "proxy");
    assert_eq!(proxy_lesson.score, Some(0.75));
    assert_eq!(proxy_lesson.chance, Some(1.0));
    assert_eq!(proxy_lesson.item_text, "Run the narrow test first");

    let by_session = f
        .handle
        .lessons()
        .supplied_items_for_session(f.session, 10, 0)
        .await?;
    assert_eq!(by_session.len(), 6);
    Ok(())
}

#[tokio::test]
async fn pending_verdict_full_batch_takes_the_newest_of_each_kind() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    f.keeper_supply("aaaaaaaaaaaa", "mod").await?;
    let lessons = [
        lesson(f.lessons[0], "proxy", Some(0.75)),
        lesson(f.lessons[1], "proxy", Some(0.75)),
    ];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &lessons, Default::default())
        .await?;
    f.handle
        .lessons()
        .record_supplied_cards(
            f.requests[0],
            f.session,
            &[card("aaaaaaaaaaaa", false)],
            Default::default(),
        )
        .await?;
    sqlx::query(
        "UPDATE memory.supplied_items SET supplied_at = supplied_at - interval '1 day'
          WHERE lesson_id = $1",
    )
    .bind(f.lessons[0])
    .execute(f.handle.pool())
    .await?;
    sqlx::query(
        "UPDATE memory.supplied_items SET supplied_at = supplied_at - interval '2 days'
          WHERE item_kind = 'card' AND session_id =
                (SELECT id FROM sessions.sessions WHERE session_uuid = $1)",
    )
    .bind(f.session)
    .execute(f.handle.pool())
    .await?;
    let items = f
        .handle
        .lessons()
        .supplied_items_for_request(f.requests[0], 10, 0)
        .await?;
    let older = items.iter().find(|i| i.lesson_id == Some(f.lessons[0]));
    let older = older.ok_or_else(|| anyhow::anyhow!("older lesson missing"))?;
    let now = Utc::now() + Duration::hours(1);
    let pending = f
        .handle
        .lessons()
        .supplied_items_pending_verdict(2, now - Duration::days(14), now, &any_session())
        .await?;
    assert_eq!(pending.len(), 2);
    assert!(pending.iter().any(|p| p.item_kind == "card"));
    assert!(pending.iter().all(|p| p.item_id != older.id));
    Ok(())
}

#[tokio::test]
async fn verdicts_figures_and_hand_sample_count_ignored_items_as_cost() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    let lessons = [
        lesson(f.lessons[0], "proxy", Some(0.75)),
        lesson(f.lessons[1], "proxy", None),
    ];
    f.handle
        .lessons()
        .record_supplied_lessons(f.requests[0], f.session, &lessons, Default::default())
        .await?;
    let now = Utc::now() + Duration::hours(1);
    let pending = f
        .handle
        .lessons()
        .supplied_items_pending_verdict(10, now - Duration::days(14), now, &any_session())
        .await?;
    assert_eq!(pending.len(), 2);
    for (item, verdict) in pending.iter().zip(["used", "ignored"]) {
        assert!(
            f.handle
                .lessons()
                .insert_supply_verdict(&NewVerdict {
                    item_id: item.item_id,
                    verdict,
                    rationale: "test",
                    evidence: "",
                    model: "fake",
                    input_text: "input",
                    question_set: None,
                })
                .await?
        );
    }
    let left = f
        .handle
        .lessons()
        .supplied_items_pending_verdict(10, now - Duration::days(14), now, &any_session())
        .await?;
    assert!(left.is_empty());

    let figures = f
        .handle
        .lessons()
        .supply_figures(Utc::now() - Duration::days(1))
        .await?;
    let row = figures
        .iter()
        .find(|r| r.item_kind == "lesson" && r.route == "proxy")
        .ok_or_else(|| anyhow::anyhow!("no lesson figure"))?;
    assert!(row.judged >= 2 && row.used >= 1 && row.ignored >= 1);
    assert!(row.bytes_ignored >= "Never stash in a shared tree".len() as i64);

    let week = Utc::now() - Duration::days(1);
    let sample = f.handle.lessons().supply_hand_sample(week, 200).await?;
    let mine = sample
        .iter()
        .find(|r| r.supplied_item_id == pending[0].item_id)
        .ok_or_else(|| anyhow::anyhow!("judged item not in this week's sample"))?;
    assert_eq!(mine.hand_verdict, None);
    assert!(
        f.handle
            .lessons()
            .set_supply_hand_verdict(pending[0].item_id, "used", "dawid")
            .await?
    );
    let sample = f.handle.lessons().supply_hand_sample(week, 200).await?;
    let checked = sample
        .iter()
        .find(|r| r.supplied_item_id == pending[0].item_id)
        .ok_or_else(|| anyhow::anyhow!("checked item left the sample"))?;
    assert_eq!(checked.hand_verdict.as_deref(), Some("used"));
    assert_eq!(
        checked.hand_verdict.as_deref(),
        Some(checked.verdict.as_str())
    );
    assert_eq!(checked.hand_checked_by.as_deref(), Some("dawid"));
    Ok(())
}

async fn proxy_card_twice_in_one_turn(f: &Fixture) -> anyhow::Result<()> {
    f.keeper_supply("bbbbbbbbbbbb", "proxy").await?;
    for request in &f.requests[..2] {
        f.handle
            .lessons()
            .record_supplied_cards(
                *request,
                f.session,
                &[card("bbbbbbbbbbbb", true)],
                Default::default(),
            )
            .await?;
    }
    sqlx::query(
        "UPDATE requests.requests SET operator_turn_id =
                (SELECT operator_turn_id FROM requests.requests WHERE id = $1)
          WHERE id = $2",
    )
    .bind(f.requests[0])
    .bind(f.requests[1])
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn pending_verdicts_proxy_card_repeated_in_turn_picks_one_row() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    proxy_card_twice_in_one_turn(&f).await?;
    let now = Utc::now() + Duration::hours(1);
    let pending = f
        .handle
        .lessons()
        .supplied_items_pending_verdict(10, now - Duration::days(14), now, &any_session())
        .await?;
    let cards: Vec<_> = pending.iter().filter(|p| p.item_kind == "card").collect();
    assert_eq!(cards.len(), 1, "{pending:?}");
    Ok(())
}

#[tokio::test]
async fn pending_verdicts_skips_sibling_of_judged_pair() -> anyhow::Result<()> {
    let f = Fixture::boot().await?;
    proxy_card_twice_in_one_turn(&f).await?;
    let first: i64 = sqlx::query_scalar(
        "SELECT id FROM memory.supplied_items WHERE request_id = $1 AND item_kind = 'card'",
    )
    .bind(f.requests[0])
    .fetch_one(f.handle.pool())
    .await?;
    f.handle
        .lessons()
        .insert_supply_verdict(&NewVerdict {
            item_id: first,
            verdict: "used",
            rationale: "test",
            evidence: "",
            model: "fake",
            input_text: "input",
            question_set: None,
        })
        .await?;
    let now = Utc::now() + Duration::hours(1);
    let pending = f
        .handle
        .lessons()
        .supplied_items_pending_verdict(10, now - Duration::days(14), now, &any_session())
        .await?;
    assert!(pending.iter().all(|p| p.item_kind != "card"), "{pending:?}");
    Ok(())
}

#[tokio::test]
async fn record_standing_seen_keeps_the_union_and_ignores_a_subset() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let db = || f.handle.lessons();
    let (a, b) = (f.lessons[0], f.lessons[1]);
    let stored = || async {
        sqlx::query_as::<_, (i64, Vec<i64>)>(
            "SELECT seen.first_request_id, seen.lesson_ids
               FROM memory.standing_lessons_seen seen
               JOIN sessions.sessions s ON s.id = seen.session_id
              WHERE s.session_uuid = $1",
        )
        .bind(f.session)
        .fetch_one(f.handle.pool())
        .await
    };

    let first = db()
        .record_standing_seen(f.requests[0], f.session, &[a, a])
        .await?;
    let union = db()
        .record_standing_seen(f.requests[1], f.session, &[b, a])
        .await?;
    let after_union = stored().await?;
    let subset = db()
        .record_standing_seen(f.requests[2], f.session, &[b])
        .await?;
    let none = db()
        .record_standing_seen(f.requests[2], f.session, &[])
        .await?;

    assert_eq!((first, union, subset, none), (1, 1, 0, 0));
    let mut both = vec![a, b];
    both.sort_unstable();
    assert_eq!(after_union, (f.requests[0], both));
    assert_eq!(stored().await?, after_union, "a subset changes nothing");
    Ok(())
}

#[tokio::test]
async fn record_standing_seen_for_an_unknown_session_writes_nothing() -> anyhow::Result<()> {
    let f = Fixture::shared().await?;
    let written = f
        .handle
        .lessons()
        .record_standing_seen(f.requests[0], Uuid::new_v4(), &[f.lessons[0]])
        .await?;
    assert_eq!(written, 0);
    Ok(())
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub(crate) async fn insert_supply_verdict(
        self,
        verdict: &NewVerdict<'_>,
    ) -> Result<bool, PersistError> {
        let done = sqlx::query_file!(
            "src/store/persistence/supplied_items/insert_verdict.sql",
            verdict.item_id,
            verdict.verdict,
            verdict.rationale,
            verdict.evidence,
            verdict.model,
            verdict.input_text,
            verdict.question_set
        )
        .execute(self.pool())
        .await?;
        Ok(done.rows_affected() == 1)
    }
}
