use super::{acts_in, delivery};
use crate::analysis::judge::two_axis::Delivery;
use crate::dossier::turn_receipts::effect::ShipKind::{Commit, Merge, PullRequest, Push};
use crate::turn_examples::outcomes::Made;
use crate::turn_examples::tests::bash;

const COMMITTED: (&str, &str) = ("git commit -qm x", "[main 1a2b3c4] x");
const PUSHED: (&str, &str) = ("git push", "   1a2b3c4..5d6e7f8  main -> main");

fn made(calls: &[(&str, &str)]) -> Made {
    Made {
        calls: calls.iter().map(|(run, said)| bash(run, said)).collect(),
        ..Made::default()
    }
}

#[test]
fn a_bare_action_names_what_was_asked() {
    for (request, acts) in [
        ("commit", vec![Commit]),
        ("Please commit and push.", vec![Commit, Push]),
        ("merge now", vec![Merge]),
        (
            "commit, push, then open a PR",
            vec![Commit, Push, PullRequest],
        ),
        ("create pull request", vec![PullRequest]),
    ] {
        assert_eq!(acts_in(request), Some(acts), "{request}");
    }
}

#[test]
fn a_request_with_a_scope_a_branch_or_a_repeat_is_left_open() {
    for request in [
        "push to main",
        "push to origin release",
        "commit everything",
        "commit it",
        "commit all the changes",
        "push, then push again",
        "push and push",
        "commit both and push",
        "merge the pr",
        "open it",
        "deploy",
        "can you commit?",
        "don't push",
        "commit the parser and fix the tests",
        "please",
        "",
    ] {
        assert_eq!(acts_in(request), None, "{request:?}");
    }
}

#[test]
fn delivery_is_told_only_by_the_receipts_of_the_asked_actions() {
    let both = [Commit, Push];
    assert_eq!(
        delivery(&both, &made(&[COMMITTED, PUSHED]), 2),
        Some(Delivery::Delivered)
    );
    let refused = (
        "git push",
        " ! [rejected]        main -> main (fetch first)",
    );
    assert_eq!(
        delivery(&both, &made(&[COMMITTED, refused]), 2),
        Some(Delivery::Partial)
    );
    assert_eq!(
        delivery(&both, &made(&[COMMITTED, ("git status", "clean")]), 2),
        Some(Delivery::Partial)
    );
    assert_eq!(
        delivery(&both, &made(&[COMMITTED, ("./ship.sh", "done")]), 2),
        None
    );
    assert_eq!(delivery(&both, &made(&[COMMITTED]), 2), None);
    assert_eq!(delivery(&both, &made(&[("git status", "clean")]), 1), None);
}

#[test]
fn a_move_with_no_certain_author_leaves_the_rest_of_the_ask_open() {
    let mut made = made(&[COMMITTED]);
    made.has_a_doubtful_move = true;
    assert_eq!(delivery(&[Commit, Push], &made, 1), None);
    assert_eq!(delivery(&[Commit], &made, 1), Some(Delivery::Delivered));
}
