use super::decided;
use super::in_time;
use super::let_through::{Share, draw_at_a_step};
use crate::lesson_cache::DrawStage;
use crate::lesson_cache::supply_hold::supplies;
use crate::llm::decisions::point::Decider;
use crate::store::persistence::lesson_injections::draws::DrawRow;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Held {
    pub lesson_id: i64,
    pub revision: i32,
    pub situational: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Entered {
    pub lesson_id: i64,
    pub chance: f64,
    pub drawn: bool,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Drawing<'a> {
    pub session: &'a str,
    pub session_id: Option<i64>,
    pub context_id: i64,
    pub attempt: Option<Uuid>,
    pub share: Share,
}

impl Drawing<'_> {
    fn rows(&self, held: &[Held]) -> Vec<DrawRow> {
        let (Some(attempt_id), Some(session_id)) = (self.attempt, self.session_id) else {
            return Vec::new();
        };
        if self.context_id == 0 {
            return Vec::new();
        }
        let has = supplies(self.session);
        let eligible = held
            .iter()
            .filter(|one| self.share.admits_at_a_step(one.situational))
            .filter(|one| !has.holds_lesson(one.lesson_id, one.revision))
            .map(|one| one.lesson_id);
        let entered = decided::enter_the_step_draw(self.session, self.context_id, eligible);
        held.iter()
            .filter(|one| entered.contains(&one.lesson_id))
            .map(|one| DrawRow {
                attempt_id,
                lesson_id: one.lesson_id,
                session_id,
                lesson_revision: Some(one.revision),
                context_id: self.context_id,
                stage: DrawStage::Step.code(),
                chance: self.share.chance(),
                drawn: draw_at_a_step(self.session, self.context_id, one.lesson_id)
                    < self.share.chance(),
            })
            .collect()
    }

    pub async fn enter(&self, decider: &Decider, held: &[Held]) -> Vec<Entered> {
        let rows = self.rows(held);
        if rows.is_empty() {
            return Vec::new();
        }
        let persist = decider.persist().clone();
        let written = tokio::spawn(async move {
            let got_in = persist.lessons().record_step_draws(&rows).await;
            got_in.map(|got_in| which(&rows, &got_in))
        });
        match in_time::heard(written).await {
            Some(Ok(Ok(entered))) => entered,
            Some(Ok(Err(error))) => {
                tracing::warn!(%error, "lesson draws at a step not recorded, so none goes out");
                Vec::new()
            }
            Some(Err(_)) | None => Vec::new(),
        }
    }
}

fn which(rows: &[DrawRow], got_in: &[i64]) -> Vec<Entered> {
    rows.iter()
        .filter(|row| got_in.contains(&row.lesson_id))
        .map(|row| Entered {
            lesson_id: row.lesson_id,
            chance: row.chance,
            drawn: row.drawn,
        })
        .collect()
}

#[cfg(test)]
#[path = "step_draw_tests.rs"]
mod tests;
