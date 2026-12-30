use chrono::{DateTime, Utc};
use serde::Serialize;

use super::moves::{self, MoveShown};
use super::summary::{Conditions, Layer, PointSummary, load_one};
use crate::llm::decisions::registry::Point;
use crate::llm::decisions::view::review::ReviewLine;
use crate::llm::decisions::view::{
    EarlierModel, EffectCount, Failure, LabelSource, MachineCalls, PromptTimes, QuestionSet,
    Source, Training, VersionCalls,
};
use crate::local_judge::LocalAnswerSettings;
use crate::store::persistence::{PersistError, PersistHandle};

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct LabelSourceShown {
    pub group: &'static str,
    pub counted: bool,
    #[serde(flatten)]
    pub source: LabelSource,
}

#[derive(Debug, Clone, Serialize)]
pub struct PointDetail {
    #[serde(flatten)]
    pub summary: PointSummary,
    pub window_days: i64,
    pub layer: Layer,
    pub answering_since: Option<DateTime<Utc>>,
    pub earlier: Option<EarlierModel>,
    pub prompt_times: Vec<PromptTimes>,
    pub questions: Vec<QuestionSet>,
    pub versions: Vec<VersionCalls>,
    pub machines: Vec<MachineCalls>,
    pub failures: Vec<Failure>,
    pub uses: Vec<EffectCount>,
    pub label_sources: Vec<LabelSourceShown>,
    pub training: Vec<Training>,
    pub sources: Vec<Source>,
    pub moves: Vec<MoveShown>,
    pub reviews: Vec<ReviewLine>,
}

pub fn group_of(writer: &str) -> &'static str {
    match writer {
        "operator" | "git" | "session" | "code" => "partial",
        "claude" | "jev" => "agreement",
        _ => "unknown",
    }
}

pub async fn load(
    persist: &PersistHandle,
    conditions: &Conditions<'_>,
    def: Point,
    judge: (&LocalAnswerSettings, &str),
) -> Result<PointDetail, PersistError> {
    let store = crate::llm::decisions::store(persist);
    let (point, since) = (def.point, conditions.since());
    let (
        (summary, read),
        questions,
        versions,
        machines,
        failures,
        label_sources,
        training,
        sources,
        moved,
        reviews,
    ) = tokio::try_join!(
        load_one(persist, conditions, def),
        store.questions_of(point, def.variants, since),
        store.calls_by_version(point, since),
        store.calls_by_machine(point, since),
        store.failures_of(point, since),
        store.label_sources_of(point, since),
        store.training_of(point, since),
        store.sources_of(point),
        store.moves_of(point),
        store.reviews_of(point, None),
    )?;
    let (answering_since, earlier) = match read.newest.first() {
        Some(newest) => {
            tokio::try_join!(store.answering_since(newest), store.earlier_model(newest))?
        }
        None => (None, None),
    };
    let prompt_times = if point == "lesson_supply" {
        store.prompt_times(since).await?
    } else {
        Vec::new()
    };
    let label_sources = label_sources
        .into_iter()
        .map(|source| LabelSourceShown {
            group: group_of(&source.writer),
            counted: source.whole_point || source.writer != "claude",
            source,
        })
        .collect();
    Ok(PointDetail {
        summary,
        window_days: conditions.days,
        layer: conditions.layer(),
        answering_since,
        earlier,
        prompt_times,
        questions,
        versions,
        machines,
        failures,
        uses: read.traced.effects,
        label_sources,
        training,
        sources,
        moves: moves::all(moved, judge.0, judge.1),
        reviews,
    })
}

#[cfg(test)]
mod tests {

    use super::*;

    #[test]
    fn a_models_label_is_agreement_and_an_event_is_a_clue() {
        assert_eq!(group_of("git"), "partial");
        assert_eq!(group_of("claude"), "agreement");
        assert_eq!(group_of("jev"), "agreement");
        assert_eq!(group_of("our_model"), "unknown");
        assert_eq!(group_of("silence"), "unknown");
    }
}
