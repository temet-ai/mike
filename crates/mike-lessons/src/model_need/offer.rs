use crate::lesson_cache::assignment::Assignment;
use crate::lesson_cache::snapshot::{LessonSnapshot, ModelOffer};
use crate::lesson_delivery::recipient;
use crate::lesson_delivery::supply_tally::SupplyTally;
use crate::llm::decisions::point::Decider;
use crate::reminders::supply_floor::model_draw::Lesson;
use crate::reminders::supply_floor::{decided, let_through::dice, model_draw};

use super::STALE;

fn matches(
    offer: &ModelOffer,
    snapshot: &LessonSnapshot,
    project: i64,
    lesson: Lesson<'_>,
) -> bool {
    offer.project_id == project
        && offer.revision == lesson.rev
        && offer.text.trim() == lesson.text
        && offer.kind == lesson.kind
        && snapshot.for_project(Some(project)).iter().any(|current| {
            current.id == lesson.id
                && current.text == offer.text
                && current.revision == lesson.rev
                && current.route.is_injection()
                && current.agent_id.is_none()
                && current.audience == offer.audience
                && !snapshot.withholds_content(current)
        })
}

pub(super) fn send(family: &str, model: &str, lesson: Lesson<'_>, chance: f64) -> bool {
    let seed = format!("model_need:{family}:{model}:{}:{}", lesson.id, lesson.rev);
    dice(&seed) < chance
}

fn enrolled(tally: &SupplyTally, session: &str, id: i64) -> bool {
    if tally
        .considered
        .iter()
        .any(|row| row.lesson_id == id && row.draw.is_some())
    {
        return true;
    }
    decided::found_in(session, decided::context_of(session), id, None)
        .and_then(|prior| prior.assignment)
        .is_some_and(|prior| prior.chance < 1.0)
}

pub(crate) async fn filter<T>(
    snapshot: &LessonSnapshot,
    (session, project, prompt): (&str, Option<i64>, &str),
    decider: Option<&Decider>,
    tally: &mut SupplyTally,
    lessons: &mut Vec<T>,
    delivered: impl Fn(&T) -> Option<Lesson<'_>>,
) {
    let guidance = &snapshot.model_guidance;
    if lessons.is_empty()
        || guidance.offers.is_empty()
        || !guidance.read_at.is_some_and(|t| t.elapsed() < STALE)
    {
        return;
    }
    let (Some(project), Some(model), Some(decider)) = (project, recipient::model(session), decider)
    else {
        return;
    };
    let Some(id) = model_draw::acting(decider, session) else {
        return;
    };
    let cold;
    let (family, cohort) = match guidance.families.get(&id) {
        Some(known) => known,
        None => {
            let relevant = lessons.iter().filter_map(&delivered).any(|lesson| {
                guidance.offers.iter().any(|((id, name, _), offer)| {
                    *id == lesson.id
                        && name == &model
                        && offer.project_id == project
                        && offer.revision == lesson.rev
                })
            });
            if !relevant {
                return;
            }
            let Some(task) = fresh_task(decider, id).await else {
                return;
            };
            cold = task;
            &cold
        }
    };
    let role = super::roles::assignment(prompt).map(|(who, issue)| {
        (
            super::roles::key(cohort, who),
            format!("issue:{}", issue.to_lowercase()),
        )
    });
    let before = lessons.len();
    lessons.retain(|row| {
        let Some(lesson) = delivered(row) else {
            return true;
        };
        let base = guidance
            .offers
            .get(&(lesson.id, model.clone(), cohort.clone()));
        let scoped = role.as_ref().and_then(|(name, issue)| {
            let offer = guidance
                .offers
                .get(&(lesson.id, model.clone(), name.clone()))?;
            super::roles::wrong_role(lesson.text, prompt).then_some((offer, issue))
        });
        let Some((offer, family)) = scoped.or_else(|| base.map(|o| (o, family))) else {
            return true;
        };
        if !matches(offer, snapshot, project, lesson) || enrolled(tally, session, lesson.id) {
            return true;
        }
        let chance = offer.chance;
        let drawn = send(family, &model, lesson, chance);
        let Some(attempt) =
            model_draw::record(decider, (session, id), &model, lesson, chance, drawn)
        else {
            return true;
        };
        tally.considered.retain(|r| r.lesson_id != lesson.id);
        if drawn {
            tally
                .model_assignments
                .push((lesson.id, Assignment { attempt, chance }));
        }
        tracing::debug!(
            model,
            lesson_id = lesson.id,
            revision = lesson.rev,
            chance,
            drawn,
            "model guidance"
        );
        drawn
    });
    tally.held_since(before - lessons.len());
}

async fn fresh_task(decider: &Decider, session: i64) -> Option<(String, String)> {
    let pool = decider.persist().pool();
    let conn = pool.try_acquire()?;
    let lookup = async move {
        let mut conn = conn;
        sqlx::query_as(
            "SELECT family, cohort FROM decisions.lesson_task_families(ARRAY[$1::bigint])",
        )
        .bind(session)
        .fetch_one(&mut *conn)
        .await
        .ok()
    };
    tokio::time::timeout(std::time::Duration::from_millis(10), lookup)
        .await
        .ok()
        .flatten()
}
