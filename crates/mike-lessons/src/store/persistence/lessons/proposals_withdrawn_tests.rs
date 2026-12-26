use super::super::{OTHER_SESSION, seed_verdict};
use super::{
    Fixture, candidates, fixture, interject, operator_says, stage_correction, stage_lesson,
    state_of, words_of,
};
use crate::store::persistence::consolidation_reads::RestoreLessonOutcome;
use crate::store::persistence::lessons::shape_apply::{RewrittenRule, ShapeRewrite};
use crate::store::persistence::lessons_repo::LessonsPersist as _;

const NOT_A_STAGE: (&str, &str) = ("interjection_kind", "instruction");

struct Refuted {
    fx: Fixture,
    interjection: i64,
    lesson: i64,
    newer_turn: i64,
}

impl Refuted {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(fx) = fixture(0.9, "resolved", true).await? else {
            return Ok(None);
        };
        let interjection = interject(&fx, stage_correction()).await?;
        let source = candidates(&fx).await?.remove(0).source;
        let lesson = stage_lesson(&fx, source, "Do not rerun the tests in a review.").await?;
        let newer = seed_verdict(
            &fx.handle,
            OTHER_SESSION,
            fx.project_id,
            0.9,
            "resolved",
            true,
        )
        .await?;
        let refuted = Self {
            interjection,
            lesson,
            newer_turn: newer.turn_id,
            fx,
        };
        refuted.says(refuted.fx.turn_id).await?;
        Ok(Some(refuted))
    }

    async fn says(&self, turn: i64) -> anyhow::Result<()> {
        words_of(&self.fx, turn, "operator").await?;
        operator_says(&self.fx, self.interjection, NOT_A_STAGE, turn).await
    }

    async fn takes_back(&self, turn: i64) -> anyhow::Result<()> {
        words_of(&self.fx, turn, "launcher").await
    }

    async fn is_out_after_a_sweep(&self, lesson: i64) -> anyhow::Result<bool> {
        self.fx
            .handle
            .lessons()
            .pending_lesson_proposals(10)
            .await?;
        let (stage, reason) = state_of(&self.fx, lesson).await?;
        assert_eq!(stage == "archived", reason.is_some());
        Ok(reason.as_deref() == Some("correction_withdrawn"))
    }

    async fn brought_back_by_hand(&self) -> anyhow::Result<()> {
        let outcome = self.fx.handle.lessons().restore_lesson(self.lesson).await?;
        anyhow::ensure!(matches!(outcome, RestoreLessonOutcome::Restored(_)));
        Ok(())
    }

    async fn restored_by(&self) -> anyhow::Result<Option<String>> {
        Ok(sqlx::query_scalar(
            "SELECT restored_by FROM memory.lesson_withdrawals WHERE lesson_id = $1",
        )
        .bind(self.lesson)
        .fetch_one(self.fx.handle.pool())
        .await?)
    }
}

#[tokio::test]
async fn words_overruled_by_a_restore_by_hand_never_count_again_and_newer_ones_do()
-> anyhow::Result<()> {
    let Some(refuted) = Refuted::new().await? else {
        return Ok(());
    };
    let (lesson, words) = (refuted.lesson, refuted.fx.turn_id);
    let newer = refuted.newer_turn;
    assert!(refuted.is_out_after_a_sweep(lesson).await?);
    refuted.takes_back(words).await?;
    assert!(!refuted.is_out_after_a_sweep(lesson).await?);
    assert_eq!(refuted.restored_by().await?.as_deref(), Some("mike"));
    words_of(&refuted.fx, words, "operator").await?;
    assert!(refuted.is_out_after_a_sweep(lesson).await?);

    refuted.brought_back_by_hand().await?;
    assert!(!refuted.is_out_after_a_sweep(lesson).await?);
    assert_eq!(refuted.restored_by().await?.as_deref(), Some("person"));
    assert!(!refuted.is_out_after_a_sweep(lesson).await?);

    refuted.says(newer).await?;
    assert!(
        refuted.is_out_after_a_sweep(lesson).await?,
        "nobody has overruled the newer words"
    );
    refuted.takes_back(newer).await?;
    assert!(
        !refuted.is_out_after_a_sweep(lesson).await?,
        "only overruled words are left"
    );
    assert!(!refuted.is_out_after_a_sweep(lesson).await?);
    refuted.fx.db.cleanup().await
}

#[tokio::test]
async fn overruled_words_do_not_take_out_the_text_that_replaced_the_restored_lesson()
-> anyhow::Result<()> {
    let Some(refuted) = Refuted::new().await? else {
        return Ok(());
    };
    assert!(refuted.is_out_after_a_sweep(refuted.lesson).await?);
    refuted.brought_back_by_hand().await?;
    let rules = [RewrittenRule {
        text: "In a review, read the test result instead of rerunning the tests.".to_owned(),
        embedding: None,
    }];
    let rewritten = refuted
        .fx
        .handle
        .lessons()
        .rewrite_lesson_into_rules(&ShapeRewrite {
            lesson_id: refuted.lesson,
            rules: &rules,
            model: "test-model",
            original_chars: 35,
            rationale: "says what to do",
        })
        .await?
        .unwrap_or_default();
    assert_eq!(rewritten.len(), 1);
    assert!(!refuted.is_out_after_a_sweep(rewritten[0]).await?);

    refuted.says(refuted.newer_turn).await?;
    assert!(refuted.is_out_after_a_sweep(rewritten[0]).await?);
    refuted.fx.db.cleanup().await
}
