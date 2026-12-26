use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, NaiveDate, Utc};
use serde::Serialize;

use super::decisions_moves::{is_a_judge, judge_of_turns};
use crate::llm::decisions::local_answers::LocalAnswerWeek;
use crate::llm::decisions::loop_store::PointCounts;
use crate::llm::decisions::moves::DecisionMove;
use crate::llm::decisions::weekly::{AnswererWeek, HoldsWeek, weeks_until};
use crate::local_judge::LocalAnswerSettings;
use crate::parts::PartSettings as _;
use crate::settings::SettingsOverlay;
use crate::settings::meta_decisions::{FLEET_POINTS, POINTS, area};
use crate::state::AppState;
use crate::steerer::decisions_loop::{self, PointScore};

#[derive(Debug, Serialize, PartialEq)]
pub struct LayerState {
    pub on: bool,
    pub reason: Option<&'static str>,
}

#[derive(Debug, Serialize)]
pub struct PointRow {
    pub point: String,
    pub label: Option<&'static str>,
    pub area: &'static str,
    pub mode: String,
    pub mode_source: &'static str,
    pub score: Option<PointScore>,
    pub weekly: Vec<AnswererWeek>,
    pub local_answers: Vec<LocalAnswerWeek>,
    pub moves: Vec<ShownMove>,
}

#[derive(Debug, Serialize, PartialEq)]
pub struct ShownMove {
    #[serde(flatten)]
    pub moved: DecisionMove,
    pub in_force: bool,
    pub decided_by: String,
}

pub fn shown(moved: DecisionMove, settings: &LocalAnswerSettings, judge: &str) -> ShownMove {
    let ours = settings.decides_corrections();
    ShownMove {
        in_force: if is_a_judge(&moved.to_answerer) {
            !ours && moved.to_answerer == judge
        } else {
            ours
        },
        decided_by: if ours { &settings.model } else { judge }.to_owned(),
        moved,
    }
}

#[derive(Debug, Serialize, PartialEq)]
pub struct SpendState {
    pub today_usd: f64,
    pub ceiling_usd: f64,
    pub reached: bool,
}

pub fn spend_state(today_usd: f64, ceiling_usd: f64) -> SpendState {
    SpendState {
        today_usd,
        ceiling_usd,
        reached: ceiling_usd > 0.0 && today_usd >= ceiling_usd,
    }
}

async fn decision_spend_today(
    persist: &crate::store::persistence::PersistHandle,
) -> Result<f64, crate::store::persistence::PersistError> {
    let day_start = Utc::now()
        .date_naive()
        .and_hms_opt(0, 0, 0)
        .map(|naive| naive.and_utc());
    let rows = persist.llm_spend_by_role(day_start, None).await?;
    let decision = crate::llm::LlmRole::Decision.as_db_value();
    Ok(rows
        .iter()
        .filter(|r| Some(r.key.as_str()) == decision)
        .map(|r| r.cost_usd)
        .sum())
}

#[derive(Debug, Serialize)]
pub struct Calibration {
    pub layer: LayerState,
    pub spend: SpendState,
    pub window_days: i64,
    pub last_loop_at: Option<DateTime<Utc>>,
    pub weeks: Vec<NaiveDate>,
    pub lesson_holds: Vec<HoldsWeek>,
    pub points: Vec<PointRow>,
}

pub fn layer_state(toggle_on: bool, has_key: bool) -> LayerState {
    match (toggle_on, has_key) {
        (false, _) => LayerState {
            on: false,
            reason: Some("off: the decisions toggle is off"),
        },
        (true, false) => LayerState {
            on: false,
            reason: Some("off: no OpenRouter key"),
        },
        (true, true) => LayerState {
            on: true,
            reason: None,
        },
    }
}

fn mode_of(overlay: &SettingsOverlay, point: &str) -> (String, &'static str) {
    if point.starts_with("fleet_") {
        return (
            "on".to_owned(),
            "fleet definition (decisions key, default on)",
        );
    }
    let mode = overlay
        .decisions_point_modes
        .get(point)
        .cloned()
        .unwrap_or_else(|| "on".to_owned());
    (mode, "setting")
}

fn row(overlay: &SettingsOverlay, point: &str, label: Option<&'static str>) -> PointRow {
    let (mode, mode_source) = mode_of(overlay, point);
    PointRow {
        point: point.to_owned(),
        label,
        area: area(point),
        mode,
        mode_source,
        score: None,
        weekly: Vec::new(),
        local_answers: Vec::new(),
        moves: Vec::new(),
    }
}

fn row_of<'a>(
    out: &'a mut Vec<PointRow>,
    overlay: &SettingsOverlay,
    point: &str,
) -> &'a mut PointRow {
    let at = out
        .iter()
        .position(|r| r.point == point)
        .unwrap_or_else(|| {
            out.push(row(overlay, point, None));
            out.len() - 1
        });
    &mut out[at]
}

pub fn rows(
    overlay: &SettingsOverlay,
    scores: Vec<PointScore>,
    weekly: Vec<AnswererWeek>,
    local_answers: Vec<LocalAnswerWeek>,
    moves: Vec<ShownMove>,
) -> Vec<PointRow> {
    let mut out: Vec<PointRow> = POINTS
        .iter()
        .map(|p| (p.point, p.label))
        .chain(FLEET_POINTS.iter().map(|p| (p.point, p.label)))
        .map(|(point, label)| row(overlay, point, Some(label)))
        .collect();
    for score in scores {
        let point = score.counts.point.clone();
        row_of(&mut out, overlay, &point).score = Some(score);
    }
    for week in weekly {
        let point = week.point.clone();
        row_of(&mut out, overlay, &point).weekly.push(week);
    }
    for week in local_answers {
        let point = week.point.clone();
        row_of(&mut out, overlay, &point).local_answers.push(week);
    }
    for moved in moves {
        let point = moved.moved.point.clone();
        row_of(&mut out, overlay, &point).moves.push(moved);
    }
    out
}

async fn scores(
    persist: &crate::store::persistence::PersistHandle,
    since: DateTime<Utc>,
) -> Result<Vec<PointScore>, crate::store::persistence::PersistError> {
    let store = crate::llm::decisions::store(persist);
    let counts: Vec<PointCounts> = store.decision_point_counts(since).await?;
    let labelled = store.labelled_decisions(since).await?;
    Ok(counts
        .into_iter()
        .map(|c| decisions_loop::score_point(c, &labelled))
        .collect())
}

struct Read {
    scores: Vec<PointScore>,
    last_loop_at: Option<DateTime<Utc>>,
    spent: f64,
    weekly: Vec<AnswererWeek>,
    local_answers: Vec<LocalAnswerWeek>,
    lesson_holds: Vec<HoldsWeek>,
    moves: Vec<DecisionMove>,
}

async fn read(
    persist: &crate::store::persistence::PersistHandle,
    since: DateTime<Utc>,
    weeks: &[NaiveDate],
) -> Result<Read, crate::store::persistence::PersistError> {
    let store = crate::llm::decisions::store(persist);
    let (scores, last_loop_at, spent, weekly, local_answers, lesson_holds, moves) = tokio::try_join!(
        scores(persist, since),
        store.last_decision_loop_at(),
        decision_spend_today(persist),
        store.weekly_answers(weeks),
        store.weekly_local_answers(weeks),
        store.weekly_lesson_holds(weeks),
        store.newest_decision_moves(),
    )?;
    Ok(Read {
        scores,
        last_loop_at,
        spent,
        weekly,
        local_answers,
        lesson_holds,
        moves,
    })
}

pub async fn get_calibration(State(state): State<AppState>) -> Response {
    let Some(persist) = state.persist() else {
        return (
            StatusCode::SERVICE_UNAVAILABLE,
            Json(serde_json::json!({ "error": "persistence is disabled; decisions are not recorded" })),
        )
            .into_response();
    };
    let toggle_on = state.in_force.toggles().decisions;
    let has_key = state
        .decision_env()
        .is_some_and(|env| env.somebody_answers());
    let overlay = state.in_force.settings();
    let since = Utc::now() - decisions_loop::WINDOW;
    let weeks = weeks_until(Utc::now());
    match read(persist, since, &weeks).await {
        Ok(read) => {
            let settings = LocalAnswerSettings::in_force(&state.in_force);
            let judge = judge_of_turns(&overlay);
            let moves = read
                .moves
                .into_iter()
                .map(|m| shown(m, &settings, &judge))
                .collect();
            Json(Calibration {
                layer: layer_state(toggle_on, has_key),
                spend: spend_state(read.spent, overlay.decisions_daily_spend_ceiling_usd),
                window_days: decisions_loop::WINDOW.num_days(),
                last_loop_at: read.last_loop_at,
                weeks,
                lesson_holds: read.lesson_holds,
                points: rows(
                    &overlay,
                    read.scores,
                    read.weekly,
                    read.local_answers,
                    moves,
                ),
            })
            .into_response()
        }
        Err(e) => (
            StatusCode::INTERNAL_SERVER_ERROR,
            Json(serde_json::json!({ "error": e.to_string() })),
        )
            .into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::decisions_moves::JEV;

    #[test]
    fn layer_state_names_why_it_is_off() {
        assert_eq!(
            layer_state(false, true).reason,
            Some("off: the decisions toggle is off")
        );
        assert_eq!(
            layer_state(true, false).reason,
            Some("off: no OpenRouter key")
        );
        assert!(layer_state(true, true).on);
    }

    #[test]
    fn spend_state_is_reached_at_the_ceiling_and_never_when_the_ceiling_is_zero() {
        assert!(!spend_state(4.99, 5.0).reached);
        assert!(spend_state(5.0, 5.0).reached);
        assert!(!spend_state(500.0, 0.0).reached);
    }

    fn moved_to_ours() -> DecisionMove {
        DecisionMove {
            point: "turn_judge".to_owned(),
            part: "corrected".to_owned(),
            from_answerer: "jev".to_owned(),
            to_answerer: "small-1".to_owned(),
            labels: None,
            from_right: None,
            to_right: None,
            difference_low: None,
            difference_high: None,
            source: "a test".to_owned(),
            moved_at: DateTime::UNIX_EPOCH,
        }
    }

    fn ours_decides() -> LocalAnswerSettings {
        LocalAnswerSettings {
            machine: "omit".to_owned(),
            model: "small-1".to_owned(),
            decides: true,
            ..LocalAnswerSettings::of_rows(&Default::default())
        }
    }

    #[test]
    fn a_move_counts_until_somebody_else_decides_that_part() {
        let switched_back = LocalAnswerSettings {
            decides: false,
            ..ours_decides()
        };
        assert!(!shown(moved_to_ours(), &switched_back, JEV).in_force);
        let back = DecisionMove {
            to_answerer: JEV.to_owned(),
            ..moved_to_ours()
        };
        assert!(shown(back.clone(), &switched_back, JEV).in_force);
        let by_claude = shown(back.clone(), &switched_back, "claude/sonnet");
        assert!(!by_claude.in_force);
        assert_eq!(by_claude.decided_by, "claude/sonnet");
        let on_again = shown(back, &ours_decides(), JEV);
        assert!(!on_again.in_force);
        assert_eq!(on_again.decided_by, "small-1");
        assert!(shown(moved_to_ours(), &ours_decides(), JEV).in_force);
    }

    #[test]
    fn rows_list_every_registered_point_and_mark_unrun_ones_without_a_score() {
        let mut overlay = SettingsOverlay::default();
        overlay
            .decisions_point_modes
            .insert("turn_judge".to_owned(), "shadow".to_owned());
        let score = decisions_loop::score_point(
            PointCounts {
                point: "correction_classifier".to_owned(),
                calls: 3,
                ..PointCounts::default()
            },
            &[],
        );
        let week = |point: &str| AnswererWeek {
            point: point.to_owned(),
            answerer: "jev".to_owned(),
            week: NaiveDate::MIN,
            calls: 1,
            latency_p50_ms: None,
            writers: Default::default(),
            checked: 0,
            checked_right: 0,
            labelled: 0,
            labelled_right: 0,
            unsure: 0,
            unsure_right: 0,
        };
        let weekly = vec![week("turn_judge"), week("rule_check"), week("rule_check")];
        let local = LocalAnswerWeek {
            point: "turn_judge".to_owned(),
            answerer: "small-1".to_owned(),
            week: NaiveDate::MIN,
            answered: 1,
            decided: 1,
            latency_p50_ms: None,
            checked: 0,
            checked_right: 0,
            unsure: 0,
            unsure_right: 0,
        };
        let moved = shown(moved_to_ours(), &ours_decides(), JEV);
        let out = rows(&overlay, vec![score], weekly, vec![local], vec![moved]);
        assert_eq!(out.len(), POINTS.len() + FLEET_POINTS.len() + 1);
        let gone = out.iter().find(|r| r.point == "rule_check");
        assert_eq!(gone.map(|r| r.weekly.len()), Some(2));
        let judge = out.iter().find(|r| r.point == "turn_judge");
        assert_eq!(judge.map(|r| r.mode.as_str()), Some("shadow"));
        assert!(judge.is_some_and(|r| r.score.is_none() && r.area == "judges"));
        assert_eq!(judge.map(|r| r.local_answers.len()), Some(1));
        assert_eq!(judge.map(|r| r.moves.len()), Some(1));
        let scored = out.iter().find(|r| r.point == "correction_classifier");
        assert!(scored.is_some_and(|r| r.score.is_some() && r.mode == "on"));
        let stop = out.iter().find(|r| r.point == "fleet_stop_check");
        assert!(stop.is_some_and(|r| r.area == "fleet" && r.mode_source.starts_with("fleet")));
    }
}
