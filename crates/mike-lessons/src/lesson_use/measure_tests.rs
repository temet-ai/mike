use super::*;

#[test]
fn ties_share_the_mean_of_their_ranks() {
    assert_eq!(ranks(&[3.0, 1.0, 3.0, 2.0]), vec![3.5, 1.0, 3.5, 2.0]);
}

#[test]
fn no_loss_in_a_few_groups_is_no_proof_of_no_loss() {
    let highest = |share, groups| share_between(share, groups).1;
    assert!(highest(0.0, 30) > 0.11);
    assert!(highest(0.0, 72) > 0.05 && highest(0.0, 74) < 0.05);
    assert!((highest(0.0, 0) - 1.0).abs() < 1e-12);
    assert!(highest(0.1, 100) > highest(0.1, 1_000));
}
