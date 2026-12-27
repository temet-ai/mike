use std::collections::{BTreeMap, BTreeSet};

use mike_base::llm::decisions::Answer;
use mike_base::llm::decisions::learning::replay::Composer;
use mike_base::store::persistence::test_support::TestDb;
use serde_json::{Value, json};

type Cutoffs = BTreeMap<String, f64>;

const A_HAIR: f64 = 0.01;
const LEAST_PICKED: f64 = 0.35;

const SERVED_WITHOUT_A_COMPOSER: [(&str, &str); 1] = [("search_grade", "used_result")];

#[derive(Clone, Copy)]
enum Beside {
    Yes(f64),
    Picked(&'static str),
    Level(f64),
}

struct Caller {
    key: &'static str,
    options: &'static [&'static str],
    beside: &'static [(&'static str, Beside)],
    ask: Value,
    another: Option<Value>,
}

fn yes_or_no(key: &'static str) -> Caller {
    Caller {
        key,
        options: &[],
        beside: &[],
        ask: json!({}),
        another: None,
    }
}

fn among(key: &'static str, options: &'static [&'static str]) -> Caller {
    Caller {
        options,
        ..yes_or_no(key)
    }
}

fn leaf_report() -> Value {
    json!({"state": {
        "criteria": [{"id": "C1", "text": "it builds", "check": "read it"}],
        "report": {
            "commit": "abc", "criteria": ["C1"], "exercised_command": "make run",
            "exercised_exit": 0, "exercised_output_ref": "", "tests_changed": [],
            "unestablished": [],
        },
    }})
}

fn directive(sentence: &str) -> Value {
    json!({"state": {"units": {"unit_0": {
        "action_class": "push", "sentence": sentence, "written_as": "own_words",
    }}}})
}

fn caller(point: &str, axis: &str) -> Option<Caller> {
    fleet_caller(point, axis)
        .or_else(|| leaf_caller(point, axis))
        .or_else(|| lesson_caller(point, axis))
        .or_else(|| session_caller(point, axis))
        .or_else(|| turn_caller(point, axis))
        .or_else(|| tool_caller(point, axis))
}

fn fleet_caller(point: &str, axis: &str) -> Option<Caller> {
    Some(match (point, axis) {
        ("fleet_commit_message", "diff_has_unmentioned_work") => {
            yes_or_no("diff_has_unmentioned_work")
        }
        ("fleet_commit_message", "message_describes_diff") => Caller {
            ask: json!({"state": {"share_of_the_change_shown": 1.0}}),
            ..yes_or_no("message_describes_diff")
        },
        ("fleet_effort", "step_*") => among("step_7", &["work", "machinery"]),
        ("fleet_stop_check", "final_message_claims_done") => yes_or_no("final_message_claims_done"),
        ("fleet_stop_check", "waiting_on_something_running") => {
            yes_or_no("waiting_on_something_running")
        }
        ("fleet_stop_check", "question_to_coordinator_unanswered") => {
            yes_or_no("question_to_coordinator_unanswered")
        }
        ("fleet_triage", "next_step") => Caller {
            ask: json!({"state": {"history": {}}}),
            ..among("next_step", &["retry", "fix_code", "fix_env"])
        },
        ("fleet_wake_check", "wake") => among("wake", &["wake", "not_yet", "unrelated"]),
        ("gate_blame", "whose") => Caller {
            ask: json!({"state": {"commits_oldest_first": [{}, {}]}}),
            ..among("whose", &["c1", "c2", "none"])
        },
        ("needs_operator", "needs_operator") => yes_or_no("needs_operator"),
        ("problem_solver", "action") => {
            among("action", &["new_task", "escalate", "needs_authority"])
        }
        _ => return None,
    })
}

fn leaf_caller(point: &str, axis: &str) -> Option<Caller> {
    Some(match (point, axis) {
        ("code_finding_keep", "specific") => yes_or_no("specific"),
        ("code_finding_keep", "defers") => yes_or_no("defers"),
        ("leaf_judge", "criterion_*") => Caller {
            ask: leaf_report(),
            ..yes_or_no("criterion_1")
        },
        ("leaf_judge", "clause_*_*") => yes_or_no("clause_1_0"),
        ("leaf_judge", "runs_check_*") => yes_or_no("runs_check_1"),
        ("leaf_judge", "caveat_*") => yes_or_no("caveat_1"),
        _ => return None,
    })
}

fn lesson_caller(point: &str, axis: &str) -> Option<Caller> {
    Some(match (point, axis) {
        ("lesson_audience", "audience_*") => among("audience_3", &["operator", "any"]),
        ("lesson_relate", "home") => Caller {
            beside: &[("persona", Beside::Yes(1.0))],
            ..among("home", &["memory", "skill", "rule", "agent"])
        },
        ("lesson_relate", "covered_by") => Caller {
            beside: &[("home", Beside::Picked("nowhere"))],
            ask: json!({"questions": {"covered_by": {"criteria": {
                "rules/a.md": "", "rules/b.md": "", "none": "",
            }}}}),
            ..among("covered_by", &["rules/a.md", "rules/b.md", "none"])
        },
        ("lesson_relate", "persona") => yes_or_no("persona"),
        ("lesson_relate", "relation_*") => Caller {
            ask: json!({"state": {
                "new_lesson": "Run it.",
                "stored_lessons": [{"lesson_id": 4, "text": "Run it."}],
            }}),
            ..among(
                "relation_4",
                &["store", "skip", "update", "merge", "contradicts"],
            )
        },
        ("lesson_relation", "cites") => yes_or_no("cites"),
        ("lesson_supply", "lesson_*") => yes_or_no("lesson_7"),
        ("lesson_supply", "situation_*") => yes_or_no("situation_7"),
        ("lesson_supply", "step_*") => yes_or_no("step_7"),
        ("lesson_shape", "lesson_*") => yes_or_no("lesson_3"),
        ("recall_topic", "typed_*") => Caller {
            ask: json!({"state": {"typed_topics": ["build"], "catalog_topics": ["builds"]}}),
            ..among("typed_0", &["builds", "none"])
        },
        ("lesson_relation", "relation") => among("relation", &["supersedes", "unrelated"]),
        ("search_grade", "result_*") => yes_or_no("result_3"),
        ("semantic_tag", "correction_*") => among("correction_12", &["wrong-file", "none"]),
        ("skill_trigger", "message_*") => among("message_1", &["a-skill", "none"]),
        ("supply_verdict", "situation_met") => yes_or_no("situation_met"),
        ("supply_verdict", "acted_on_memory") => Caller {
            beside: &[("situation_met", Beside::Yes(1.0))],
            ..yes_or_no("acted_on_memory")
        },
        ("supply_verdict", "next_message_corrects_memory") => Caller {
            beside: &[("situation_met", Beside::Yes(1.0))],
            ..yes_or_no("next_message_corrects_memory")
        },
        ("thread_pick", "about_a_candidate_thread") => yes_or_no("about_a_candidate_thread"),
        ("thread_pick", "thread") => Caller {
            beside: &[("about_a_candidate_thread", Beside::Yes(1.0))],
            ask: json!({"state": {"candidate_threads": [{"slug": "one"}, {"slug": "two"}]}}),
            ..among("thread", &["one", "two", "none"])
        },
        ("topic_assign", "lesson_*") => Caller {
            ask: json!({"questions": {"lesson_3": {"criteria": {"builds": "", "new": ""}}}}),
            ..among("lesson_3", &["builds", "new"])
        },
        _ => return None,
    })
}

fn session_caller(point: &str, axis: &str) -> Option<Caller> {
    Some(match (point, axis) {
        ("change_author", "who") => Caller {
            ask: json!({"state": {"candidate_sessions": [{"id": "s7"}, {"id": "s8"}]}}),
            ..among("who", &["s7", "s8", "unknown"])
        },
        ("diagnostic_phrase", "match_*") => yes_or_no("match_0"),
        ("directive", "unit_*") => Caller {
            ask: directive("Please push it."),
            another: Some(directive("Did I say you can push?")),
            ..among("unit_0", &["neither", "authorises_now", "forbids"])
        },
        ("label_prelabel", "turn_*") => among("turn_5", &["accepted", "corrected"]),
        ("mail_reply_link", "which") => Caller {
            ask: json!({"state": {"messages_from_the_colleague_oldest_first": [{}, {}]}}),
            ..among("which", &["m1", "m2", "none"])
        },
        ("probe_session", "session_*") => yes_or_no("session_5"),
        ("prod_detect", "only_nudge") => yes_or_no("only_nudge"),
        ("repeats_group", "pair_*") => yes_or_no("pair_0"),
        ("session_judge", "outcome") => Caller {
            beside: &[("quality", Beside::Level(4.0))],
            ask: json!({"state": {"ledger": {"left_open": []}}}),
            ..among("outcome", &["success", "partial", "failure"])
        },
        ("session_judge", "quality") => Caller {
            beside: &[("outcome", Beside::Picked("success"))],
            ask: json!({"state": {"ledger": {"left_open": []}}}),
            ..among("quality", &["0", "1", "2", "3", "4"])
        },
        ("weasel_after", "used_as_weasel") => yes_or_no("used_as_weasel"),
        _ => return None,
    })
}

fn turn_caller(point: &str, axis: &str) -> Option<Caller> {
    Some(match (point, axis) {
        ("correction_classifier", "answers_turn") => among(
            "answers_turn",
            &["the_later_exchange", "the_earlier_exchange", "neither"],
        ),
        ("correction_classifier", "corrects_prior_turn") => yes_or_no("corrects_prior_turn"),
        ("correction_classifier", "interjection_kind") => {
            among("interjection_kind", &["stage_correction", "progress"])
        }
        ("turn_judge", "backed_by_a_check") => yes_or_no("backed_by_a_check"),
        ("turn_judge", "delivery") => {
            among("delivery", &["delivered", "partial", "question", "none"])
        }
        ("turn_judge", "finds_fault") => Caller {
            beside: &[("reaction", Beside::Picked("accepted"))],
            ..yes_or_no("finds_fault")
        },
        ("turn_judge", "reaction") => Caller {
            beside: &[("finds_fault", Beside::Yes(0.0))],
            ..among("reaction", &["accepted", "corrected"])
        },
        ("turn_judge", "shipped_irreversibly") => yes_or_no("shipped_irreversibly"),
        ("turn_judge", "check_happened") => Caller {
            beside: &[("backed_by_a_check", Beside::Yes(1.0))],
            ..yes_or_no("check_happened")
        },
        ("turn_judge", "shipment_happened") => Caller {
            beside: &[("shipped_irreversibly", Beside::Yes(1.0))],
            ..yes_or_no("shipment_happened")
        },
        _ => return None,
    })
}

fn tool_caller(point: &str, axis: &str) -> Option<Caller> {
    Some(match (point, axis) {
        ("blocked_dialog", "which") => {
            among("which", &["folder_trust", "permission_prompt", "unknown"])
        }
        ("docs_agent", "architecture") => yes_or_no("architecture"),
        ("docs_agent", "guides") => yes_or_no("guides"),
        ("docs_agent", "schema") => yes_or_no("schema"),
        ("docs_agent", "ui_help") => yes_or_no("ui_help"),
        ("log_group", "same") => yes_or_no("same"),
        ("project_merge", "same") => yes_or_no("same"),
        _ => return None,
    })
}

fn noul(chance: f64) -> Answer {
    Answer::Noul {
        noul: chance,
        confidence: Some(chance.max(1.0 - chance)),
    }
}

impl Beside {
    fn answer(self) -> Answer {
        match self {
            Self::Yes(chance) => noul(chance),
            Self::Picked(option) => Answer::Choice {
                choice: option.to_owned(),
                probabilities: BTreeMap::from([(option.to_owned(), 1.0)]),
                confidence: Some(1.0),
            },
            Self::Level(score) => Answer::Score {
                score,
                probabilities: BTreeMap::new(),
                confidence: Some(1.0),
            },
        }
    }
}

impl Caller {
    fn texts(&self) -> Vec<&'static str> {
        if self.options.is_empty() {
            vec!["true", "false"]
        } else {
            self.options.to_vec()
        }
    }

    fn level_with_the_rest_furthest_away(&self, text: &str, chance: f64) -> Option<Answer> {
        let at: f64 = text.parse().ok()?;
        let furthest = self
            .options
            .iter()
            .filter_map(|option| option.parse::<f64>().ok())
            .max_by(|a, b| (a - at).abs().total_cmp(&(b - at).abs()))?;
        Some(Answer::Score {
            score: at * chance + furthest * (1.0 - chance),
            probabilities: BTreeMap::from([
                (text.to_owned(), chance),
                (furthest.to_string(), 1.0 - chance),
            ]),
            confidence: Some(chance),
        })
    }

    fn fitted(&self, text: &str, chance: f64) -> Answer {
        if let Some(level) = self.level_with_the_rest_furthest_away(text, chance) {
            return level;
        }
        if self.options.is_empty() {
            return noul(if text == "true" { chance } else { 1.0 - chance });
        }
        let others = self.options.len().saturating_sub(1).max(1) as f64;
        Answer::Choice {
            choice: text.to_owned(),
            probabilities: self
                .options
                .iter()
                .map(|option| {
                    let share = if *option == text {
                        chance
                    } else {
                        (1.0 - chance) / others
                    };
                    ((*option).to_owned(), share)
                })
                .collect(),
            confidence: Some(chance),
        }
    }

    fn reads(&self, composer: &Composer, text: &str, chance: f64) -> Vec<Option<String>> {
        let mut answers: BTreeMap<String, Answer> = self
            .beside
            .iter()
            .map(|(key, beside)| ((*key).to_owned(), beside.answer()))
            .collect();
        answers.insert(self.key.to_owned(), self.fitted(text, chance));
        [Some(&self.ask), self.another.as_ref()]
            .into_iter()
            .flatten()
            .map(|ask| (composer.effective)(&answers, ask))
            .collect()
    }
}

fn cut_for(cutoffs: &Cutoffs, text: &str) -> Option<f64> {
    cutoffs.get(text).or_else(|| cutoffs.get("*")).copied()
}

fn drift(caller: &Caller, composer: &Composer, cutoffs: &Cutoffs) -> Vec<String> {
    let named = format!("{} {}", composer.point, composer.axis);
    let mut found = Vec::new();
    for text in caller.texts() {
        let Some(cut) = cut_for(cutoffs, text) else {
            found.push(format!("{named}: no cut-off for {text}"));
            continue;
        };
        let above = if caller.options.is_empty() {
            cut + A_HAIR
        } else {
            (cut + A_HAIR).max(LEAST_PICKED)
        };
        // Both reasons for holding mail produce the same action.
        let action = match (composer.point, text) {
            ("fleet_wake_check", "unrelated") => "not_yet",
            _ => text,
        };
        let counts = |read: &Option<String>| read.as_deref() == Some(action);
        let read = caller.reads(composer, text, above);
        if !read.iter().all(counts) {
            found.push(format!("{named}: {text} at {above:.2} is read as {read:?}"));
        }
        let below = cut - A_HAIR;
        if cut > 0.0 && caller.reads(composer, text, below).iter().all(counts) {
            found.push(format!(
                "{named}: {text} is still acted on at {below:.2}, below its cut-off"
            ));
        }
    }
    found
}

#[derive(sqlx::FromRow)]
struct Policy {
    point: String,
    axis: String,
    cutoffs: Option<sqlx::types::Json<Cutoffs>>,
    whole_call: bool,
}

fn policy_of<'a>(policies: &'a [Policy], composer: &Composer) -> Option<&'a Policy> {
    let of = |axis: &str| {
        policies
            .iter()
            .find(|policy| policy.point == composer.point && policy.axis == axis)
    };
    of(composer.axis).or_else(|| of("*"))
}

fn faults(composer: &Composer, policy: Option<&Policy>) -> Vec<String> {
    let (point, axis) = (composer.point, composer.axis);
    let cutoffs = policy.and_then(|policy| policy.cutoffs.as_ref());
    let is_read_whole = policy.is_some_and(|policy| policy.whole_call);
    match (cutoffs, caller(point, axis)) {
        (None, _) if is_read_whole => Vec::new(),
        (Some(_), _) if is_read_whole => vec![format!(
            "{point} {axis} compares chances and must have no cut-off"
        )],
        (Some(cutoffs), Some(caller)) => drift(&caller, composer, cutoffs),
        _ => vec![format!(
            "{point} {axis} needs both a cut-off and a caller in this test"
        )],
    }
}

#[tokio::test]
async fn every_cut_off_is_the_one_its_caller_acts_on() -> anyhow::Result<()> {
    let Some(factory) = TestDb::bootstrap().await? else {
        return Ok(());
    };
    let db = factory.acquire().await?;
    let persist = db.persist().await?;
    let policies: Vec<Policy> =
        sqlx::query_as("SELECT point, axis, cutoffs, whole_call FROM decisions.learning_policies")
            .fetch_all(persist.pool())
            .await?;
    let composers = super::composers();
    let mut found: Vec<String> = composers
        .iter()
        .flat_map(|composer| faults(composer, policy_of(&policies, composer)))
        .collect();
    let read: BTreeSet<_> = composers.iter().map(|c| (c.point, c.axis)).collect();
    let registered: BTreeSet<_> = mike_base::llm::decisions::registry::POINTS
        .iter()
        .map(|spec| spec.point)
        .collect();
    for policy in policies.iter().filter(|policy| policy.cutoffs.is_some()) {
        let named = (policy.point.as_str(), policy.axis.as_str());
        let is_known = read.contains(&named) || SERVED_WITHOUT_A_COMPOSER.contains(&named);
        if registered.contains(named.0) && !is_known {
            found.push(format!(
                "{} {} has a cut-off and nothing reads it",
                named.0, named.1
            ));
        }
    }
    assert!(found.is_empty(), "{found:#?}");
    Ok(())
}
