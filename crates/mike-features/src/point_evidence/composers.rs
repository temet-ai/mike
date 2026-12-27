use std::collections::BTreeMap;

use serde_json::Value;

use crate::analysis::phrase_point;
use crate::api::eval::prelabel;
use crate::dossier::directive_point::{self, effective::as_mike_would_act};
use crate::dossier::probe_point;
use crate::judge_worker::session_poll::jev as session_judge;
use crate::llm::decisions::Answer;
use crate::llm::decisions::learning::replay::Composer;
use crate::llm::decisions::point::Asked;
use crate::llm::decisions::this_answer::this_answer;
use crate::steerer::prod_point;
use crate::weasel_intercept::after as weasel_after;

pub const SETTLED_BY_RULE: &str = "settled_by_rule";

type Answers = BTreeMap<String, Answer>;

fn probe(answers: &Answers, ask: &Value) -> Option<String> {
    let (_, answer) = this_answer(answers, ask)?;
    Some(probe_point::compose::says_probe(answer.noul()?).to_string())
}

fn nudge(answers: &Answers, ask: &Value) -> Option<String> {
    if let Some(by_rule) = ask.get(SETTLED_BY_RULE).and_then(Value::as_bool) {
        return Some(by_rule.to_string());
    }
    let verdict = prod_point::compose(&Asked::answered(answers.clone()))?;
    Some(verdict.is_prod.to_string())
}

fn phrase(answers: &Answers, ask: &Value) -> Option<String> {
    let (_, answer) = this_answer(answers, ask)?;
    Some(phrase_point::is_an_excuse(answer.noul()?).to_string())
}

fn reaction(answers: &Answers, ask: &Value) -> Option<String> {
    let (question, _) = this_answer(answers, ask)?;
    let asked = Asked::answered(answers.clone());
    prelabel::label_in(&asked, question).map(|(label, _)| label.to_owned())
}

fn hedge(answers: &Answers, _: &Value) -> Option<String> {
    let verdict = weasel_after::compose(&Asked::answered(answers.clone()))?;
    Some(verdict.weasel.to_string())
}

fn composer(
    point: &'static str,
    axis: &'static str,
    effective: fn(&Answers, &Value) -> Option<String>,
) -> Composer {
    Composer {
        point,
        axis,
        version: 1,
        effective,
    }
}

fn of_a_whole_session(
    axis: &'static str,
    effective: fn(&Answers, &Value) -> Option<String>,
) -> Composer {
    Composer {
        version: 2,
        ..composer(session_judge::POINT, axis, effective)
    }
}

pub fn composers() -> Vec<Composer> {
    vec![
        composer(probe_point::POINT, "session_*", probe),
        composer(directive_point::POINT, "unit_*", as_mike_would_act),
        composer(prod_point::POINT, prod_point::questions::ONLY_NUDGE, nudge),
        composer(phrase_point::POINT, "match_*", phrase),
        composer(prelabel::POINT, "turn_*", reaction),
        of_a_whole_session(
            session_judge::questions::OUTCOME,
            session_judge::effective::outcome,
        ),
        of_a_whole_session(
            session_judge::questions::QUALITY,
            session_judge::effective::quality,
        ),
        composer(
            weasel_after::POINT,
            weasel_after::questions::USED_AS_WEASEL,
            hedge,
        ),
    ]
}
