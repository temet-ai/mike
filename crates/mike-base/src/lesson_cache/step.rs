use super::relevance::{LessonRelevance, newest_of_each_rule, within_budget};
use super::session_audience::SessionAudience;
use super::situation::{Choice, ChosenBy, Placed};
use super::snapshot::{InjectableLesson, Repeats};
use super::supply_hold;

pub const STEP_FLOOR: f32 = 0.45;

pub struct StepAsk<'q> {
    pub session: &'q str,
    pub words: &'q str,
    pub audience: &'q SessionAudience,
    pub limit: usize,
}

#[derive(Debug, Default)]
pub struct NearStep<'a> {
    pub near: Vec<Placed<'a>>,
    pub below_floor: usize,
    pub over_budget: usize,
    pub best_match: Option<f32>,
    pub semantic_ready: bool,
}

impl LessonRelevance {
    pub async fn near_step<'a>(
        &self,
        lessons: &[&'a InjectableLesson],
        ask: &StepAsk<'_>,
        repeats: &Repeats,
    ) -> NearStep<'a> {
        let Some(matches) = self.meanings(ask.words, lessons).await else {
            return NearStep::default();
        };
        let supplies = supply_hold::supplies(ask.session);
        let mut ranked: Vec<(&'a InjectableLesson, f32)> = lessons
            .iter()
            .copied()
            .filter(|lesson| lesson.agent_id.is_none() && ask.audience.admits(lesson))
            .filter_map(|lesson| {
                let fade = self.standing(&supplies, lesson).factor()?;
                let matched = matches.get(&lesson.id)?;
                Some((lesson, matched * fade as f32))
            })
            .collect();
        ranked.sort_by(|a, b| b.1.total_cmp(&a.1));
        let above = ranked.partition_point(|(_, matched)| *matched >= STEP_FLOOR);
        let fan = u32::try_from(above).unwrap_or(u32::MAX);
        let likely: Vec<Placed<'a>> = ranked
            .iter()
            .take(above)
            .map(|&(lesson, matched)| placed(lesson, matched, fan))
            .collect();
        let near = within_budget(&newest_of_each_rule(&likely, repeats), ask.limit);
        NearStep {
            below_floor: ranked.len() - above,
            over_budget: likely.len() - near.len(),
            best_match: ranked.first().map(|(_, matched)| *matched),
            semantic_ready: true,
            near,
        }
    }
}

fn placed(lesson: &InjectableLesson, matched: f32, fan: u32) -> Placed<'_> {
    Placed {
        lesson,
        relevance: matched,
        choice: Choice {
            rule: ChosenBy::Step,
            revision: Some(lesson.revision),
            fan: Some(fan),
            by_words: Some(false),
            ..Choice::TEXT
        },
    }
}

#[cfg(test)]
#[path = "step_tests.rs"]
mod tests;
