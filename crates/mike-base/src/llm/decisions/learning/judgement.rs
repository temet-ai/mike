use super::super::compare::{Comparison, USUAL_DOUBT, chance_of_as_many_wins};
use super::{Decision, Figures, Forbidden};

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

fn gives_more_forbidden_answers(found: Forbidden, replaces_a_fit: bool) -> bool {
    found.only_after > found.only_before
        && (!replaces_a_fit
            || chance_of_as_many_wins(found.only_after, found.only_before) <= USUAL_DOUBT)
}

pub(super) fn judged(figures: &Figures, replaces_a_fit: bool) -> (Decision, String) {
    let compared = &figures.compared;
    let found = figures.forbidden;
    if gives_more_forbidden_answers(found, replaces_a_fit) {
        let reason = format!(
            "it gave an answer that may never be wrong in {} cases where today's did not, against {} the other way round",
            found.only_after, found.only_before
        );
        return (Decision::Kept, reason);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_refit_is_not_refused_for_one_more_forbidden_answer() {
        let more = |only_after, only_before, replaces_a_fit| {
            let found = Forbidden {
                only_before,
                only_after,
            };
            gives_more_forbidden_answers(found, replaces_a_fit)
        };
        assert!(more(1, 0, false));
        assert!(!more(1, 0, true));
        assert!(!more(4, 3, true));
        assert!(more(6, 0, true));
        assert!(!more(0, 0, false) && !more(2, 3, false));
    }
}
