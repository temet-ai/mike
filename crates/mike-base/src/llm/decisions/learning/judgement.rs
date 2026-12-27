use super::{Decision, Figures, LEAST_COVERAGE_FOR_SPEED, MOST_MICROS, Policy, Setting};

pub(super) fn judged(figures: &mut Figures, setting: &Setting<'_>) -> (Decision, String) {
    let compared = &figures.compared;
    let policy = setting.policy;
    if compared.groups < policy.test_groups() {
        let mut reason = format!(
            "only {} of the {} groups needed have an answer of today to compare with",
            compared.groups,
            policy.test_groups()
        );
        let partly = figures.on_part_of_the_point.pairs;
        if partly > 0 {
            reason.push_str(&format!(
                "; {partly} more cases come from sources that prove only part of what is asked"
            ));
        }
        return (Decision::Kept, reason);
    }
    if let Some(reason) = veto(figures, policy) {
        return (Decision::Kept, reason);
    }
    let range = format!(
        "{:+.1} points right by cost, {:.1}% interval {:+.1} to {:+.1}, on {} cases of {} groups",
        compared.gain * 100.0,
        compared.certainty * 100.0,
        compared.gain_low * 100.0,
        compared.gain_high * 100.0,
        compared.pairs,
        compared.groups
    );
    let lucky = compared.chance_of_luck > (1.0 - compared.certainty) / 2.0;
    let proven = figures.bound.as_ref().is_none_or(|bound| {
        bound.gain_low > policy.min_gain && bound.chance_of_luck <= (1.0 - compared.certainty) / 2.0
    });
    if compared.gain_low > policy.min_gain && !lucky && proven {
        return (Decision::Better, range);
    }
    figures.try_speed = policy.speed_margin.is_some_and(|margin| {
        setting.in_force.is_none()
            && figures.bound.as_ref().is_none_or(|b| b.unknown == 0)
            && figures.coverage >= LEAST_COVERAGE_FOR_SPEED
            && compared.gain_low >= -margin
    });
    if let Some(bound) = &figures.bound
        && bound.unknown > 0
        && !proven
    {
        return (
            Decision::Kept,
            format!(
                "{} unmeasured live outcomes leave a lower bound of {:+.1} points. Observed {range}",
                bound.unknown,
                bound.gain_low * 100.0
            ),
        );
    }
    if figures.try_speed {
        return (
            Decision::Kept,
            format!("needs comparable timing measurements, {range}"),
        );
    }
    (
        Decision::Kept,
        format!(
            "not shown to be better by {:.1} points: {range}",
            policy.min_gain * 100.0
        ),
    )
}

fn veto(figures: &Figures, policy: &Policy) -> Option<String> {
    if let Some(mistake) = &figures.never_allowed {
        return Some(format!("in a test case {mistake}"));
    }
    if let Some(reason) = figures.bound.as_ref().and_then(|bound| bound.veto.as_ref()) {
        return Some(reason.clone());
    }
    if figures.calibration_cases_missing > 0 {
        let needed = figures.calibration_cases_missing;
        return Some(if figures.bound.is_some() {
            format!(
                "calibration needs {needed} more independent cases in the weeks before the test"
            )
        } else {
            format!(
                "calibration needs {needed} more cases that stand for everything the point is asked"
            )
        });
    }
    if !figures.unproven.is_empty() {
        return Some(format!(
            "the test has too few cases to show how it does where the right answer is {}",
            figures.unproven.join(", ")
        ));
    }
    if figures.lost_answers > 0 {
        return Some(format!(
            "{} earlier answers have no proven replacement or fallback",
            figures.lost_answers
        ));
    }
    let worse = figures.compared.worse_answers(policy);
    if !worse.is_empty() {
        return Some(format!(
            "it is wrong more often than today where the right answer is {}",
            worse.join(", ")
        ));
    }
    let commonest = [&figures.commonest, &figures.commonest_on_the_whole_point];
    if let Some(commonest) = commonest.into_iter().flatten().find(|c| c.gain <= 0.0) {
        return Some(format!(
            "always giving the commonest answer is right as often ({} against {} of {})",
            commonest.before_right, commonest.after_right, commonest.pairs
        ));
    }
    if figures.is_flawless {
        return Some(
            "it is right in every test case, which usually means that an input shows how the label was made; \
             if that is not so, put it in force by hand"
                .to_owned(),
        );
    }
    let reserved = &figures.reserved;
    if reserved.losses > reserved.wins && reserved.pairs > 0 {
        return Some(format!(
            "on the cases kept only for testing it loses {} and wins {}",
            reserved.losses, reserved.wins
        ));
    }
    (figures.micros > MOST_MICROS).then(|| {
        format!(
            "it takes {} microseconds for an answer, {MOST_MICROS} at most",
            figures.micros
        )
    })
}
