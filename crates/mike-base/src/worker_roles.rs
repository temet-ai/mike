use crate::llm::LlmRole;
use crate::llm::provider::ModelTier;

#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ModelNeed {
    pub key: &'static str,
    pub tier: Option<ModelTier>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Need {
    None,
    Models(&'static [ModelNeed]),
    Chain { key: &'static str },
    Embedder,
    Reranker,
    ClaudeCli,
}

#[derive(Debug, PartialEq, Eq)]
pub struct RoleSpec {
    pub name: &'static str,
    pub needs: Need,
}

const fn role(name: &'static str, needs: Need) -> RoleSpec {
    RoleSpec { name, needs }
}

const fn model(key: &'static str, tier: ModelTier) -> ModelNeed {
    ModelNeed {
        key,
        tier: Some(tier),
    }
}

pub static JUDGE_WORKER: RoleSpec = role(
    "judge_worker",
    Need::Models(&[model("judge_worker.model", ModelTier::Standard)]),
);
pub static SESSION_JUDGE: RoleSpec = role(
    "session_judge",
    Need::Models(&[model("session_judge.model", ModelTier::Fast)]),
);
pub static STEERER: RoleSpec = role(
    "steerer",
    Need::Models(&[model("steerer.model", ModelTier::Strong)]),
);
pub static EVAL: RoleSpec = role(
    "eval",
    Need::Models(&[model("steerer.model", ModelTier::Strong)]),
);
pub static LESSON_PROPOSER: RoleSpec = role(
    "lesson_proposer",
    Need::Models(&[model("judge_lessons.model", ModelTier::Fast)]),
);
pub static SUPPLY_VERDICT: RoleSpec = role("supply_verdict", DECISIONS_LOOP.needs);
pub static SUPPLY_VERDICT_MODEL: RoleSpec = role(
    "supply_verdict",
    Need::Models(&[model("judge_lessons.model", ModelTier::Fast)]),
);
pub static LESSON_RELATIONS: RoleSpec = role(
    "lesson_relations",
    Need::Models(&[
        model("lesson_relations.proposer_model", ModelTier::Strong),
        model("lesson_relations.adjudicator_model", ModelTier::Strong),
    ]),
);
pub static DECISIONS_LOOP: RoleSpec = role(
    "decisions_loop",
    Need::Models(&[ModelNeed {
        key: "decisions.model",
        tier: None,
    }]),
);
pub static SIDE_CALL_ROSTER: RoleSpec = role(
    "side_call_roster",
    Need::Chain {
        key: "side_calls.models",
    },
);
pub static KNOWLEDGE_EMBEDDING: RoleSpec = role("knowledge_embedding", Need::Embedder);
pub static WRIGHT_ENGINEER: RoleSpec = role("wright_engineer", Need::ClaudeCli);
pub static WRIGHT_CONVERSATION: RoleSpec = role("wright_conversation", Need::ClaudeCli);
pub static MEMORY_KEEPER_CARDS: RoleSpec = role(
    "memory_keeper_cards",
    Need::Models(&[ModelNeed {
        key: "decisions.model",
        tier: None,
    }]),
);
pub static MEMORY_REVIEW: RoleSpec = role("memory_review", Need::ClaudeCli);
pub static LEARNING_AUDIT: RoleSpec = role("learning_audit", Need::None);
pub static USAGE_AUDIT: RoleSpec = role("usage_audit", Need::None);
pub static WRIGHT_WATCH: RoleSpec = role("wright_watch", Need::ClaudeCli);
pub static WRIGHT_REMEDIES: RoleSpec = role("wright_remedies", Need::None);
pub static WRIGHT_FOLLOWUPS: RoleSpec = role("wright_followups", Need::None);
pub static PROMPT_CACHE_SCAN: RoleSpec = role("prompt_cache_scan", Need::None);
pub static WORK_REGISTRY: RoleSpec = role("work_registry", Need::None);
pub static SEARCH_EVENTS_USED: RoleSpec = role("search_events_used", Need::None);
pub static SEAT_MEMORY_INDEX: RoleSpec = role("seat_memory_index", Need::None);
pub static SESSION_LIFECYCLE: RoleSpec = role("session_lifecycle", Need::None);
pub static LESSON_UPKEEP: RoleSpec = role("lesson_upkeep", Need::None);
pub static LESSON_CONSOLIDATION: RoleSpec = role("lesson_consolidation", Need::Embedder);

pub static KNOWN_ROLES: [&RoleSpec; 24] = [
    &JUDGE_WORKER,
    &SESSION_JUDGE,
    &STEERER,
    &EVAL,
    &LESSON_PROPOSER,
    &SUPPLY_VERDICT,
    &LESSON_RELATIONS,
    &DECISIONS_LOOP,
    &KNOWLEDGE_EMBEDDING,
    &WRIGHT_ENGINEER,
    &WRIGHT_CONVERSATION,
    &MEMORY_KEEPER_CARDS,
    &MEMORY_REVIEW,
    &LEARNING_AUDIT,
    &USAGE_AUDIT,
    &WRIGHT_WATCH,
    &WRIGHT_REMEDIES,
    &WRIGHT_FOLLOWUPS,
    &PROMPT_CACHE_SCAN,
    &WORK_REGISTRY,
    &SEARCH_EVENTS_USED,
    &SEAT_MEMORY_INDEX,
    &SESSION_LIFECYCLE,
    &LESSON_UPKEEP,
];

impl RoleSpec {
    pub fn needs_setting(&self, key: &str) -> bool {
        if self == &SUPPLY_VERDICT && SUPPLY_VERDICT_MODEL.needs_setting(key) {
            return true;
        }
        let slot_tier = crate::llm::provider::slot_for_key(key).map(|slot| slot.tier);
        match self.needs {
            Need::Models(models) => models.iter().any(|need| {
                need.key == key
                    || (need.tier.is_some()
                        && (key == crate::llm::provider::PROVIDER_KEY
                            || slot_tier.is_some_and(|tier| need.tier == Some(tier))))
            }),
            Need::Chain { key: own } => own == key,
            _ => false,
        }
    }
}

pub fn known() -> impl Iterator<Item = &'static RoleSpec> {
    let of_parts = crate::parts::registered().roles.iter();
    KNOWN_ROLES.iter().chain(of_parts).copied()
}

pub fn roles_needing(key: &str, held: &[String]) -> Vec<&'static str> {
    known()
        .filter(|spec| held.iter().any(|role| role == spec.name) && spec.needs_setting(key))
        .map(|spec| spec.name)
        .collect()
}

pub fn names() -> Vec<&'static str> {
    known()
        .filter(|spec| *spec != &EVAL)
        .map(|spec| spec.name)
        .collect()
}

pub fn spec(name: &str) -> Option<&'static RoleSpec> {
    known().find(|spec| spec.name == name)
}

pub fn job(name: &str) -> Option<&'static RoleSpec> {
    spec(name)
}

pub fn llm(role: LlmRole) -> Option<&'static RoleSpec> {
    role.as_db_value().and_then(spec)
}
