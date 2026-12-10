use serde::Serialize;
use uuid::Uuid;

use crate::llm::model_ref::{ModelRef, Provider};
use crate::llm::provider::{LlmProvider, MODEL_SETTING_KEYS, PROVIDER_KEY, ProviderPolicy, SLOTS};
use crate::machine_state::{Capabilities, MachineNow, Verdict};
use mike_base::settings::local_llm::SIDE_CALL_MODELS_KEY;
use mike_base::settings::meta_decisions::MODEL_KEY as DECISIONS_MODEL_KEY;

#[cfg(test)]
#[path = "setting_capability_check.rs"]
mod setting_capability_check;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct NotRunOn {
    pub machine_uuid: Uuid,
    pub name: String,
    pub reason: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Refusal {
    pub reason: String,
    pub machines: Vec<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum Shape {
    One(Vec<ModelRef>),
    Chain(Vec<ModelRef>),
}

pub fn is_checked_key(key: &str) -> bool {
    MODEL_SETTING_KEYS.contains(&key)
        || key == DECISIONS_MODEL_KEY
        || key == SIDE_CALL_MODELS_KEY
        || key == PROVIDER_KEY
        || SLOTS.iter().any(|slot| slot.key == key)
}

fn provider_of(provider: LlmProvider) -> Option<Provider> {
    match provider {
        LlmProvider::OpenRouter => Some(Provider::OpenRouter),
        LlmProvider::Claude => Some(Provider::Claude),
        LlmProvider::Codex => Some(Provider::Codex),
        LlmProvider::Agy => Some(Provider::Agy),
        LlmProvider::PerRole => None,
    }
}

fn shape(key: &str, value: &serde_json::Value, policy: &ProviderPolicy) -> Option<Shape> {
    if key == SIDE_CALL_MODELS_KEY {
        let links: Vec<ModelRef> = value
            .as_array()?
            .iter()
            .filter_map(|item| item.as_str().map(str::trim))
            .filter(|item| !item.is_empty())
            .map(ModelRef::parse)
            .collect();
        return (!links.is_empty()).then_some(Shape::Chain(links));
    }
    if key == PROVIDER_KEY {
        let provider = provider_of(LlmProvider::parse(value.as_str()?.trim())?)?;
        let models: Vec<ModelRef> = policy
            .tier_models(provider)
            .into_iter()
            .map(ModelRef::parse)
            .collect();
        return Some(Shape::One(models));
    }
    let model = value.as_str().map(str::trim).filter(|m| !m.is_empty())?;
    Some(Shape::One(vec![ModelRef::parse(model)]))
}

fn unknown_to(models: &[ModelRef], up: &[&MachineNow]) -> Option<Refusal> {
    let mut machines = Vec::new();
    let mut providers = Vec::new();
    for machine in up.iter().filter(|machine| machine.caps_known) {
        for model in models {
            if !machine.capabilities().knows(model.provider) {
                machines.push(machine.name.clone());
                providers.push(model.provider.as_str());
            }
        }
    }
    machines.dedup();
    providers.sort_unstable();
    providers.dedup();
    (!machines.is_empty()).then(|| Refusal {
        reason: format!(
            "{} {} a build that does not know the {} provider; deploy a newer build there first",
            machines.join(", "),
            if machines.len() == 1 { "runs" } else { "run" },
            providers.join(", ")
        ),
        machines,
    })
}

fn verdict_for(machine: &MachineNow, models: &[ModelRef], chain: bool) -> Verdict {
    verdict_in(machine.capabilities(), models, chain)
}

fn verdict_in(capabilities: &Capabilities, models: &[ModelRef], chain: bool) -> Verdict {
    let verdicts = models.iter().map(|model| capabilities.can_run(model));
    if chain {
        let mut reasons = Vec::new();
        let mut unknown = false;
        for verdict in verdicts {
            match verdict {
                Verdict::Yes => return Verdict::Yes,
                Verdict::Unknown => unknown = true,
                Verdict::No(reason) => reasons.push(reason),
            }
        }
        if unknown {
            return Verdict::Unknown;
        }
        return Verdict::No(reasons.join("; "));
    }
    verdicts.fold(Verdict::Yes, |all, verdict| match (all, verdict) {
        (Verdict::No(reason), _) | (_, Verdict::No(reason)) => Verdict::No(reason),
        (Verdict::Unknown, _) | (_, Verdict::Unknown) => Verdict::Unknown,
        _ => Verdict::Yes,
    })
}

fn unknown_reason(machine: &MachineNow, models: &[ModelRef]) -> String {
    if !machine.caps_known {
        return "has not reported what it can run".to_owned();
    }
    let mut nouns: Vec<String> = models
        .iter()
        .flat_map(|model| machine.capabilities().unchecked(model))
        .map(|capability| capability.noun())
        .collect();
    nouns.dedup();
    format!("has not checked {} yet", nouns.join(" or "))
}

pub fn machine_verdict(
    key: &str,
    value: &serde_json::Value,
    policy: &ProviderPolicy,
    capabilities: &Capabilities,
) -> Option<Verdict> {
    if !is_checked_key(key) {
        return None;
    }
    let shape = shape(key, value, policy)?;
    Some(match &shape {
        Shape::One(models) => verdict_in(capabilities, models, false),
        Shape::Chain(models) => verdict_in(capabilities, models, true),
    })
}

pub fn check(
    key: &str,
    value: &serde_json::Value,
    policy: &ProviderPolicy,
    machines: &[MachineNow],
) -> Result<Vec<NotRunOn>, Refusal> {
    if !is_checked_key(key) {
        return Ok(Vec::new());
    }
    let Some(shape) = shape(key, value, policy) else {
        return Ok(Vec::new());
    };
    let (models, chain) = match &shape {
        Shape::One(models) => (models.as_slice(), false),
        Shape::Chain(models) => (models.as_slice(), true),
    };
    let up: Vec<&MachineNow> = machines.iter().filter(|machine| machine.up).collect();
    if let Some(refusal) = unknown_to(models, &up) {
        return Err(refusal);
    }
    let verdicts: Vec<(&MachineNow, Verdict)> = up
        .iter()
        .map(|machine| (*machine, verdict_for(machine, models, chain)))
        .collect();
    if !verdicts.is_empty() && verdicts.iter().all(|(_, verdict)| verdict.is_no()) {
        let named: Vec<String> = models.iter().map(ModelRef::format).collect();
        return Err(Refusal {
            reason: format!(
                "no machine that is up can run {}: {}",
                named.join(", "),
                verdicts
                    .iter()
                    .map(|(machine, verdict)| match verdict {
                        Verdict::No(reason) => format!("{}: {reason}", machine.name),
                        _ => machine.name.clone(),
                    })
                    .collect::<Vec<_>>()
                    .join("; ")
            ),
            machines: verdicts
                .iter()
                .map(|(machine, _)| machine.name.clone())
                .collect(),
        });
    }
    Ok(verdicts
        .into_iter()
        .filter_map(|(machine, verdict)| {
            let reason = match verdict {
                Verdict::Yes => return None,
                Verdict::Unknown => unknown_reason(machine, models),
                Verdict::No(reason) => reason,
            };
            Some(NotRunOn {
                machine_uuid: machine.machine_uuid,
                name: machine.name.clone(),
                reason,
            })
        })
        .collect())
}
