use super::second_judge::MOST_PER_DAY;
use super::spawn_decision_labels;
use super::worker::WORKER;
use crate::api::decisions_fitted::post_in_force;
use crate::lesson_cache::DrawShares;
use crate::parts::{FromRef, Job, Part, PartSettings, Route, SettingReader};
use crate::settings::SettingApplies;
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, route};

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    AppState: FromRef<S>,
{
    Part {
        settings: LabelSettings::declared(),
        jobs: vec![Job::new(&[WORKER], spawn_decision_labels)],
        routes: vec![Route::new(
            route(
                "POST",
                "/api/decisions/fitted/in-force",
                Coverage::Exempt {
                    reason: "The operator takes a fitted decision model out, or puts one back, by hand. It changes what every machine answers, so no session has a use for it.",
                },
            ),
            post_in_force,
        )],
        ..Part::named("decision_labels")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LabelSettings {
    pub fitted_models: bool,
    pub second_judge_per_day: i64,
    pub let_through_percent: i64,
    pub let_through_percent_programs: i64,
    pub let_through_early_per_thousand: i64,
}

impl LabelSettings {
    pub fn draw_shares(&self) -> DrawShares {
        DrawShares {
            held_from_a_person: self.let_through_percent as f64 / 100.0,
            held_from_a_program: self.let_through_percent_programs as f64 / 100.0,
            below_the_match: self.let_through_early_per_thousand as f64 / 1_000.0,
        }
    }
}

impl PartSettings for LabelSettings {
    const GROUP: &'static str = "Decisions";
    const APPLIES: SettingApplies = SettingApplies::NextCycle;

    fn read(from: &mut SettingReader<'_>) -> Self {
        Self {
            fitted_models: from.bool(
                "decision_labels.fitted_models",
                true,
                "Models fitted on what happened",
                "mike fits small models on what really happened after its decisions, tests each on newer cases, and lets one answer a question only where it was right more often than today's answer. Off, none is fitted and none answers, on every machine.",
            ),
            second_judge_per_day: from.int(
                "decision_labels.second_judge_per_day",
                10,
                0..=MOST_PER_DAY,
                "Second answers per point and day",
                "How many of the decision model's answers a day, at each decision point whose answers nothing else checks, the lesson judge's Claude model answers again from the same stored facts. Claude's answer is the label the decision model is scored on. One is asked an hour at each point, so 24 is the most a day. 0 asks none. It works only while the decisions toggle is on.",
            ),
            let_through_percent: from.int(
                "decision_labels.let_through_percent",
                5,
                0..=100,
                "Held lessons sent anyway (%)",
                "How many in a hundred of the lessons mike holds back go to the session anyway, picked at random, so that mike learns whether holding them was right. Each one is marked, and its supply verdict says whether the session used it. A lesson whose situation has not come up is never sent this way. The same share holds for lessons held back after a tool step, once for each lesson and context; at 100 those stay held. Sessions that a program runs have their own share below. 0 sends none.",
            ),
            let_through_percent_programs: from.int(
                "decision_labels.let_through_percent_programs",
                5,
                0..=99,
                "Held lessons sent anyway, program sessions (%)",
                "The same share for sessions that a program runs: a fleet's seats, temet-work and mike's own jobs. A session you spawn and work in yourself is not one of them. Every held lesson can be picked there, also one whose situation has not come up, because most lessons are held for that reason. 0 sends none.",
            ),
            let_through_early_per_thousand: from.int(
                "decision_labels.let_through_early_per_thousand",
                5,
                0..=100,
                "Lessons that match too weakly, sent anyway (in a thousand)",
                "A lesson that matches a prompt too weakly is left out before anything asks about it, so mike never learns when that was wrong. This many in a thousand of the three nearest ones go out anyway, and as many again are kept back and compared with them. One goes out only where the prompt has room for another lesson, and never one of another audience. 0 sends none.",
            ),
        }
    }
}
