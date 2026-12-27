use chrono::{DateTime, Utc};
use serde::Serialize;
use serde_json::Value;

use super::curve::{self, Step, TestedOn};
use super::learned::{self, LearnedShown, Requirement};
use super::moves::{self, MoveShown};
use super::summary::{Conditions, Layer, PointSummary, Share, load_one};
use crate::llm::decisions::registry::Point;
use crate::llm::decisions::view::review::ReviewLine;
use crate::llm::decisions::view::{
    Activation, EarlierModel, EffectCount, Failure, Fit, LabelSource, MachineCalls, PromptTimes,
    QuestionSet, Source, Terms, Training, VersionCalls,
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

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct FitShown {
    #[serde(flatten)]
    pub fit: Fit,
    pub before: Option<Share>,
    pub after: Option<Share>,
    pub gain_low: Option<f64>,
    pub gain_high: Option<f64>,
    pub gain: Option<f64>,
    pub certainty: Option<f64>,
    pub curve: Vec<Step>,
    pub tested_on: Option<TestedOn>,
    pub requirements: Vec<Requirement>,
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
    pub needs: Vec<Requirement>,
    pub fits: Vec<FitShown>,
    pub activations: Vec<Activation>,
    pub learned: LearnedShown,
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

fn test_scope(metrics: &Value) -> Option<String> {
    let live = &metrics["live_test"];
    let count = |field: &str| live[field].as_u64();
    let paired = count("paired")?;
    let eligible = count("eligible")?;
    let pending = count("no_outcome")?;
    let missing = count("no_reference")? + count("no_context")?;
    let mut summary = format!("The live test compared {paired} of {eligible} eligible decisions.");
    if pending > 0 {
        summary.push_str(&format!(" {pending} lacked an independent outcome."));
    }
    if missing > 0 {
        summary.push_str(&format!(
            " {missing} lacked a matching answer or the original context."
        ));
    }
    if let Some(gain) = live["worst_case"]["gain_low"]
        .as_f64()
        .filter(|_| paired > 0)
        && paired < eligible
    {
        summary.push_str(&format!(
            " Counting every gap as a loss puts the lower bound at {:+.1} points.",
            gain * 100.0
        ));
    }
    Some(summary)
}

fn fit_shown(mut fit: Fit, terms: &[Terms]) -> FitShown {
    if let Some(summary) = test_scope(&fit.metrics) {
        fit.reason = format!("{}. {summary}", fit.reason.trim_end_matches('.'));
    }
    let compared = fit.metrics.get("compared");
    let count = |key: &str| compared.and_then(|c| c.get(key)).and_then(Value::as_i64);
    let gain = |key: &str| compared.and_then(|c| c.get(key)).and_then(Value::as_f64);
    let share = |key: &str| {
        Some(Share {
            right: count(key)?,
            total: count("pairs")?,
        })
    };
    FitShown {
        before: share("before_right"),
        after: share("after_right"),
        gain_low: gain("gain_low"),
        gain_high: gain("gain_high"),
        gain: gain("gain"),
        certainty: gain("certainty"),
        curve: curve::steps(&fit.metrics, &fit.counts, fit.key.starts_with("lessons:")),
        tested_on: curve::tested_on(&fit.metrics),
        requirements: learned::requirements_of(&fit, terms),
        fit,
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
        sources,
        learned,
        moved,
        reviews,
    ) = tokio::try_join!(
        load_one(persist, conditions, def),
        store.questions_of(point, def.variants, since),
        store.calls_by_version(point, since),
        store.calls_by_machine(point, since),
        store.failures_of(point, since),
        store.label_sources_of(point, since),
        store.learned_at(point, since),
        store.moves_of(point),
        store.reviews_of(point, None),
    )?;
    let here = read.here(conditions);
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
    let label_sources = sources
        .into_iter()
        .map(|source| LabelSourceShown {
            group: group_of(&source.writer),
            counted: source.whole_point || source.writer != "claude",
            source,
        })
        .collect();
    let mut needs = learned::needs(&learned.fits, &learned.terms);
    if needs.is_empty() && point != "lesson_supply" {
        needs = learned::needs_without_a_case(&learned.sources);
    }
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
        training: learned.training,
        sources: learned.sources,
        needs,
        fits: learned
            .fits
            .into_iter()
            .map(|fit| fit_shown(fit, &learned.terms))
            .collect(),
        activations: learned.activations,
        learned: learned::shown(read.uses, conditions.fitted_models, here),
        moves: moves::all(moved, judge.0, judge.1),
        reviews,
    })
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn fit(metrics: Value) -> Fit {
        Fit {
            key: "run:1".to_owned(),
            id: 1,
            variant: "mail_reply_link_v1".to_owned(),
            axis: "which".to_owned(),
            at: DateTime::UNIX_EPOCH,
            manifest: "0".repeat(64),
            decision: "kept".to_owned(),
            reason: "a test".to_owned(),
            windows: Value::Null,
            counts: Value::Null,
            metrics,
            policy: Value::Null,
            artifact_id: Some(3),
            compared_with: None,
            code_version: Some("1".to_owned()),
            train: Some(80),
            calibration: Some(20),
            test: Some(40),
            reserved: Some(0),
            unusable: None,
        }
    }

    #[test]
    fn a_fit_shows_both_answers_on_the_same_cases_and_a_thin_one_shows_none() {
        let compared = json!({"compared": {
            "pairs": 40, "before_right": 31, "after_right": 34, "gain_low": -0.02, "gain_high": 0.17,
            "gain": 0.075, "certainty": 0.975
        }});
        let shown = fit_shown(fit(compared), &[]);
        let share = |right| Some(Share { right, total: 40 });
        assert_eq!((shown.before, shown.after), (share(31), share(34)));
        assert_eq!((shown.gain_low, shown.gain_high), (Some(-0.02), Some(0.17)));
        let thin = fit_shown(fit(json!({})), &[]);
        assert_eq!((thin.before, thin.gain_low), (None, None));
    }

    #[test]
    fn live_coverage_explains_the_gaps_without_inflating_the_score() {
        let input = fit(json!({
            "compared": {"pairs": 8, "before_right": 4, "after_right": 6},
            "live_test": {"paired": 8, "eligible": 13, "no_outcome": 2, "no_reference": 1,
                "no_context": 2, "worst_case": {"gain_low": -0.28}}
        }));
        let shown = fit_shown(input, &[]);
        assert_eq!(shown.after, Some(Share { right: 6, total: 8 }));
        let reason = &shown.fit.reason;
        assert!(reason.contains("compared 8 of 13"));
        assert!(reason.contains("2 lacked an independent outcome"));
        assert!(reason.contains("3 lacked a matching answer"));
        assert!(reason.contains("-28.0 points"));
        assert_eq!(test_scope(&json!({})), None);
    }

    #[test]
    fn a_models_label_is_agreement_and_an_event_is_a_clue() {
        assert_eq!(group_of("git"), "partial");
        assert_eq!(group_of("claude"), "agreement");
        assert_eq!(group_of("jev"), "agreement");
        assert_eq!(group_of("our_model"), "unknown");
        assert_eq!(group_of("silence"), "unknown");
    }
}
