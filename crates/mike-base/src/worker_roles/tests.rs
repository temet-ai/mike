use std::collections::HashSet;

use super::*;
use crate::llm::provider::MODEL_SETTING_KEYS;

const LEASED_LLM_ROLES: [LlmRole; 5] = [
    LlmRole::JudgeWorker,
    LlmRole::SessionJudge,
    LlmRole::Steerer,
    LlmRole::Eval,
    LlmRole::LessonProposer,
];

#[test]
fn every_llm_role_has_a_role_spec() {
    for role in LEASED_LLM_ROLES {
        assert!(llm(role).is_some(), "{role:?} has no RoleSpec");
    }
    assert!(spec("lesson_relations").is_some());
}

#[test]
fn every_role_has_a_need() {
    let mut seen = HashSet::new();
    for spec in KNOWN_ROLES {
        assert!(seen.insert(spec.name), "{} is declared twice", spec.name);
        if let Need::Models(models) = spec.needs {
            assert!(
                !models.is_empty(),
                "{} needs an empty model list",
                spec.name
            );
        }
    }
}

#[test]
fn every_model_setting_key_is_needed_by_a_role() {
    let needed: HashSet<&str> = KNOWN_ROLES
        .iter()
        .filter_map(|spec| match spec.needs {
            Need::Models(models) => Some(models.iter().map(|need| need.key)),
            _ => None,
        })
        .flatten()
        .collect();
    for key in MODEL_SETTING_KEYS {
        assert!(needed.contains(key), "{key} is read by no role's need");
    }
}

#[test]
fn lesson_relations_needs_both_models() {
    let Need::Models(models) = LESSON_RELATIONS.needs else {
        panic!("lesson_relations needs models");
    };
    let keys: Vec<&str> = models.iter().map(|need| need.key).collect();
    assert_eq!(
        keys,
        [
            "lesson_relations.proposer_model",
            "lesson_relations.adjudicator_model"
        ]
    );
}
