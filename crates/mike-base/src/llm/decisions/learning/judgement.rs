use super::super::compare::Comparison;
use super::{Decision, Figures, Setting};

fn measured(compared: &Comparison) -> String {
    format!(
        "{} against {} of {} right, {:+.1} points by cost, {:.1}% interval {:+.1} to {:+.1}, {} groups",
        compared.after_right,
        compared.before_right,
        compared.pairs,
        compared.gain * 100.0,
        compared.certainty * 100.0,
        compared.gain_low * 100.0,
        compared.gain_high * 100.0,
        compared.groups
    )
}

fn is_worse(compared: &Comparison, replaces_a_fit: bool) -> bool {
    compared.pairs > 0
        && if replaces_a_fit {
            compared.gain < 0.0
        } else {
            compared.gain_high < 0.0
        }
}

pub(super) fn judged(figures: &Figures, setting: &Setting<'_>) -> (Decision, String) {
    let compared = &figures.compared;
    let (before, after) = figures.forbidden;
    if after > before {
        return (
            Decision::Kept,
            format!("it gave an answer that may never be wrong {after} times, today's {before}"),
        );
    }
    if is_worse(compared, setting.in_force.is_some()) {
        let reason = format!("it is worse than today's answers: {}", measured(compared));
        return (Decision::Kept, reason);
    }
    let reason = if compared.pairs == 0 {
        "no case has both a known outcome and an answer of today to compare with".to_owned()
    } else {
        measured(compared)
    };
    (Decision::Activated, reason)
}
