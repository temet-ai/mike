use serde_json::json;

use super::super::selection_fit::refresh;
use super::super::{Pass, Tick};
use super::*;
use crate::lesson_cache::selection_model::{Cut, Cuts, Priors, SelectionModel};
use crate::lesson_use::examples::{examples, manifest};
use crate::lesson_use::standing::Learnt;
use crate::store::persistence::lesson_fits::CANDIDATE;
use crate::store::persistence::lessons::selection::{FitRow, KeptFit};
use crate::store::persistence::lessons::situation_test_fixture::SituationFixture;

const GIVEN: &str = "WITH family AS (
         INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         SELECT gen_random_uuid(), $2, now(), now() FROM generate_series(1, $5)
         RETURNING id),
     item AS (
         INSERT INTO memory.supplied_items
                (session_id, request_id, item_kind, lesson_id, route, item_text, supplied_at)
         SELECT family.id, $1, 'lesson', l.id, 'tether', l.text,
                now()
                - (dense_rank() OVER (ORDER BY family.id) - 1) * $6 * interval '1 day' / $5
           FROM family CROSS JOIN memory.lessons l
          WHERE l.id IN ($3, $4)
         RETURNING id, lesson_id, supplied_at)
     INSERT INTO decisions.lesson_receipts
            (supplied_item_id, revision, verdict, applicable, both_ways, available_at, writer, source,
             source_key, exposed_at)
     SELECT id, 1, CASE WHEN lesson_id = $3 THEN 'used' ELSE 'not_applicable' END,
            lesson_id = $3, true, supplied_at, 'session', 'lesson_action_v1', 'tool:' || id,
            supplied_at
       FROM item";
const TIMED: &str = "INSERT INTO decisions.lesson_prompt_timings
        (request_id, session_uuid, client, server_outcome, server_us, budget_ms, fit_tried, fit_us,
         client_host, received_at, client_outcome, elapsed_ms, prompt_ms)
 SELECT gen_random_uuid(), md5((n % 40)::text)::uuid, 'tether', 'ok', 200000, 500, $1, $2,
        'desk', CASE WHEN $3 THEN now() END, CASE WHEN $3 THEN 'ok' END,
        CASE WHEN $3 THEN 250 END, CASE WHEN $3 THEN 260 END
   FROM generate_series(1, 120) n";

struct Two {
    f: SituationFixture,
    always_used: i64,
    never_applies: i64,
}

impl Two {
    async fn lessons() -> anyhow::Result<Self> {
        let f = SituationFixture::isolated().await?;
        Ok(Self {
            always_used: f.lesson("Run `scripts/cx` for every build").await?,
            never_applies: f.lesson("Run `scripts/lint-rust` for every crate").await?,
            f,
        })
    }

    async fn given(&self, families: i32, over_days: i32) -> anyhow::Result<()> {
        sqlx::query(GIVEN)
            .bind(self.f.requests[0])
            .bind(self.f.project)
            .bind(self.always_used)
            .bind(self.never_applies)
            .bind(families)
            .bind(over_days)
            .execute(self.f.handle.pool())
            .await?;
        Ok(())
    }

    async fn timed(&self, fit: i64, micros: i64, told: bool) -> anyhow::Result<()> {
        let timed = sqlx::query(TIMED).bind(fit).bind(micros).bind(told);
        timed.execute(self.f.handle.pool()).await?;
        Ok(())
    }

    async fn pass(&self, now: DateTime<Utc>) -> anyhow::Result<(Option<i64>, KeptFit)> {
        let mut tick = Tick::Ran(Pass::default());
        refresh(&self.f.handle, &mut tick, (now, true)).await;
        if let Tick::Ran(pass) = &tick {
            anyhow::ensure!(!pass.database_failed, "the pass failed: {:?}", pass.error);
        }
        let lessons = || self.f.handle.lessons();
        let running = lessons().selection_in_force().await?;
        let newest = lessons().selection_fits(1).await?.into_iter().next();
        let newest = newest.ok_or_else(|| anyhow::anyhow!("nothing was fitted"))?;
        Ok((running.map(|running| running.fit_id), newest))
    }

    async fn made(&self) -> anyhow::Result<FitRow> {
        let hold_what_never_applies = Cut {
            hold_below: Some(0.3),
            keep: None,
        };
        let mut model = SelectionModel::share_of_each_lesson(None, Priors::EVEN);
        model.cuts = Cuts {
            warm: hold_what_never_applies,
            cold: Cut::default(),
        };
        let known_at = self.f.database_now().await?;
        let evidence = self.f.rebuilt().await?;
        let found = examples(&evidence, known_at);
        Ok(FitRow {
            known_at,
            manifest: manifest(&found),
            decision: CANDIDATE,
            reason: "a test".to_owned(),
            compared_with: None,
            model: Some(serde_json::to_value(model)?),
            report: json!({}),
            retired: Vec::new(),
            learnt_from: found.iter().map(Learnt::of).collect(),
            exclusions_known: evidence.basis.exclusions,
        })
    }

    async fn candidate(&self) -> anyhow::Result<i64> {
        let made = self.made().await?;
        Ok(self.f.handle.lessons().store_selection_fit(&made).await?)
    }
}

#[tokio::test]
async fn a_candidate_comes_in_force_only_after_new_sessions_and_prompts_that_clients_had_in_time()
-> anyhow::Result<()> {
    let two = Two::lessons().await?;
    two.given(30, 40).await?;
    let fit = two.candidate().await?;
    let now = Utc::now();
    let hours = |count: i64| now + Duration::hours(count);
    let (running, waiting) = two.pass(hours(1)).await?;
    assert_eq!((running, waiting.id), (None, fit), "no other fit is made");
    let why = waiting.waits_for.unwrap_or_default();
    assert!(
        why.contains("no machine has served") && why.contains("0 of 30 new"),
        "{why}"
    );

    two.given(40, 0).await?;
    two.timed(fit, 300, false).await?;
    let (running, untold) = two.pass(hours(2)).await?;
    let why = untold.waits_for.unwrap_or_default();
    assert!(
        running.is_none() && why.contains("100 told nothing") && why.contains("40 of 30 new"),
        "{why}"
    );

    two.timed(fit, 300, true).await?;
    let (running, confirmed) = two.pass(hours(3)).await?;
    assert_eq!((running, confirmed.id), (Some(fit), fit));
    assert!(confirmed.confirmed_at.is_some() && confirmed.waits_for.is_none());
    let in_time = confirmed.report.pointer("/trial/timing/0/in_time");
    assert_eq!(in_time, Some(&json!(100)));
    two.f.db.cleanup().await
}

#[tokio::test]
async fn a_fit_in_force_that_becomes_slow_goes_out() -> anyhow::Result<()> {
    let two = Two::lessons().await?;
    two.given(30, 40).await?;
    let fit = two.f.put_in_force(&two.made().await?).await?;
    two.timed(fit, 9_000, true).await?;
    let (running, _) = two.pass(Utc::now() + Duration::hours(2)).await?;
    assert_eq!(running, None);
    let fits = two.f.handle.lessons().selection_fits(10).await?;
    let out = fits.into_iter().find(|kept| kept.id == fit);
    let why = out.and_then(|out| out.taken_back_why).unwrap_or_default();
    assert!(why.contains("9000 microseconds"), "{why}");
    two.f.db.cleanup().await
}

#[tokio::test]
async fn a_candidate_that_is_too_slow_fails_without_ever_deciding() -> anyhow::Result<()> {
    let two = Two::lessons().await?;
    two.given(30, 40).await?;
    let fit = two.candidate().await?;
    two.timed(fit, 9_000, true).await?;
    let (running, failed) = two.pass(Utc::now() + Duration::hours(1)).await?;
    assert_eq!((running, failed.id), (None, fit));
    let why = failed.taken_back_why.unwrap_or_default();
    assert!(why.contains("9000 microseconds"), "{why}");
    assert_eq!(failed.confirmed_at, None);
    two.f.db.cleanup().await
}

#[tokio::test]
async fn a_fit_in_force_from_before_these_proofs_is_not_loaded_and_goes_out() -> anyhow::Result<()>
{
    let two = Two::lessons().await?;
    two.given(30, 40).await?;
    let fit = two.candidate().await?;
    sqlx::query("UPDATE memory.lesson_selection_fits SET decision = 'activated', gates = 0")
        .execute(two.f.handle.pool())
        .await?;
    let lessons = || two.f.handle.lessons();
    assert_eq!(lessons().selection_in_force().await?, None, "before a pass");
    two.pass(Utc::now()).await?;
    let fits = lessons().selection_fits(10).await?;
    let old = fits.into_iter().find(|kept| kept.id == fit);
    let why = old.and_then(|old| old.taken_back_why).unwrap_or_default();
    assert!(why.contains("without the proofs"), "{why}");
    two.f.db.cleanup().await
}
