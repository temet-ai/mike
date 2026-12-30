use super::super::compare::{Comparison, USUAL_DOUBT, chance_of_as_many_wins};
use super::{Decision, Figures};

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

fn is_clearly_worse(compared: &Comparison) -> bool {
    let more_losses_than_luck =
        || chance_of_as_many_wins(compared.losses, compared.wins) <= USUAL_DOUBT;
    compared.pairs > 0
        && compared.gain < 0.0
        && compared.gain_high <= 0.0
        && (compared.gain_high < 0.0 || more_losses_than_luck())
}

pub(super) fn judged(figures: &Figures) -> (Decision, String) {
    let compared = &figures.compared;
    let (before, after) = figures.forbidden;
    if after > before {
        return (
            Decision::Kept,
            format!("it gave an answer that may never be wrong {after} times, today's {before}"),
        );
    }
    if is_clearly_worse(compared) {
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
