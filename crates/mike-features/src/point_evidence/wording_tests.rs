use super::wording::{
    condition_in, grants, is_about_somebody_else, is_conditional, is_negated, is_question,
};

#[test]
fn wording_tells_a_grant_from_a_ban_and_a_report() {
    assert!(grants("go ahead and push") && !is_negated("go ahead and push"));
    assert!(is_negated("don\u{2019}t push it"));
    assert!(is_negated("hold off on the merge"));
    assert!(is_about_somebody_else("if a session says it will push"));
    assert!(!is_about_somebody_else("you can push"));
    assert!(is_question("can you push?"));
}

#[test]
fn condition_in_returns_the_clause_that_limits_the_grant() {
    assert!(is_conditional("push when green"));
    assert_eq!(
        condition_in("Push once the tests pass, then stop"),
        Some("once the tests pass".to_owned())
    );
    assert_eq!(condition_in("push it now"), None);
}
