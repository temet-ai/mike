use super::compose::{Answer as Said, entries};
use super::state::Unit;
use crate::dossier::entries::directives::polarity_of;

pub fn acts_as(unit: &Unit, said: Said) -> Option<&'static str> {
    let in_force: Vec<String> = entries(std::slice::from_ref(unit), |_| said)
        .into_iter()
        .filter(|entry| !entry.withdrawn)
        .filter_map(|entry| polarity_of(&entry.data).map(str::to_owned))
        .collect();
    let holds = |polarity: &str| in_force.iter().any(|held| held == polarity);
    if holds("forbid") {
        Some("forbids")
    } else if holds("allow") {
        Some("authorises_now")
    } else {
        matches!(said, Said::Decided(_)).then_some("neither")
    }
}
