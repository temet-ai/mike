use super::{chance_of_review, is_blind, is_sampled_although_confident, provenance};
use crate::api::eval::prelabel::Prelabel;

fn prelabel(uncertain: bool) -> Prelabel {
    Prelabel {
        label: "accepted".to_owned(),
        probability: if uncertain { 0.5 } else { 0.95 },
        uncertain,
        record_id: Some(9),
        version: "v".to_owned(),
    }
}

fn share(of: impl Fn(i64) -> bool) -> f64 {
    let hits = (0..10_000).filter(|id| of(*id)).count();
    f64::from(u32::try_from(hits).unwrap_or(0)) / 10_000.0
}

#[test]
fn the_draws_are_stable_and_near_their_share() {
    assert_eq!(is_blind(51_558), is_blind(51_558));
    let sampled = share(is_sampled_although_confident);
    assert!((0.08..0.12).contains(&sampled), "{sampled}");
    let blind = share(is_blind);
    assert!((0.36..0.44).contains(&blind), "{blind}");
}

#[test]
fn a_confident_turn_drawn_for_review_is_always_blind() {
    assert!(
        (0..10_000)
            .filter(|id| is_sampled_although_confident(*id))
            .all(is_blind)
    );
}

#[test]
fn chance_of_review_is_lower_only_for_a_confident_suggestion() {
    assert!((chance_of_review(Some(&prelabel(false))) - 0.1).abs() < 1e-9);
    assert!((chance_of_review(Some(&prelabel(true))) - 1.0).abs() < 1e-9);
    assert!((chance_of_review(None) - 1.0).abs() < 1e-9);
}

#[test]
fn provenance_names_the_suggestion_and_whether_it_was_hidden() {
    let found = provenance(1, Some(&prelabel(true)));
    assert_eq!(found["blind"], is_blind(1));
    assert_eq!(found["suggested"], "accepted");
    assert_eq!(found["suggested_by"], "v");
    assert!(provenance(1, None)["suggested"].is_null());
}
