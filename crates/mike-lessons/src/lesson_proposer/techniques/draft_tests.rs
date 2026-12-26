use super::*;
use crate::lesson_delivery::worked_example::WorkedExample;

const MAX_CHARS: usize = 500;

fn step(input: &str, output: &str, failed: bool) -> Step {
    Step {
        tool: "Bash".to_owned(),
        input: input.to_owned(),
        output: output.to_owned(),
        failed,
    }
}

fn steps() -> Vec<Step> {
    vec![
        step("run suite", "socket path too long", true),
        step(
            "export TMPDIR=/t\nrun suite --only sockets",
            "12 passed",
            false,
        ),
        step("cat notes", "nothing here", false),
    ]
}

fn draft() -> Draft {
    Draft {
        worth_keeping: true,
        slug: "Shorten the test directory".to_owned(),
        trigger: "When a socket test fails, path too long on macOS".to_owned(),
        method: "The session printed the resolved path and moved the directory nearer the root."
            .to_owned(),
        proof: "the socket suite passing after the move.".to_owned(),
        limits: "only macOS was tested.".to_owned(),
        method_quote: "export TMPDIR=/t run suite".to_owned(),
        proof_quote: "12 passed".to_owned(),
        reason: "It names where the length came from.".to_owned(),
    }
}

fn refused(change: impl Fn(&mut Draft)) -> Option<Refusal> {
    let mut changed = draft();
    change(&mut changed);
    changed.tidied().verified(&steps(), MAX_CHARS).err()
}

#[test]
fn verified_draft_has_the_agreed_text_and_reads_as_a_worked_example() -> anyhow::Result<()> {
    let kept = draft().tidied().verified(&steps(), MAX_CHARS)?;
    assert_eq!(
        kept.text(),
        "Previously, when a socket test fails; path too long on macOS, the session printed the \
         resolved path and moved the directory nearer the root. Verified by the socket suite \
         passing after the move. Limits: only macOS was tested."
    );
    assert_eq!(kept.topic(), "technique:shorten-the-test-directory");
    assert!(WorkedExample::read(&kept.text()).is_some());
    Ok(())
}

#[test]
fn verified_draft_keeps_no_quote_of_the_captured_calls() -> anyhow::Result<()> {
    let kept = draft().tidied().verified(&steps(), MAX_CHARS)?;
    assert_eq!(kept.method_quote, "");
    assert_eq!(kept.proof_quote, "");
    assert_eq!(kept.reason, "It names where the length came from.");
    Ok(())
}

#[test]
fn verified_refuses_a_quote_that_the_calls_do_not_hold() {
    assert_eq!(
        refused(|d| d.method_quote = "never ran this".to_owned()),
        Some(Refusal::MethodNotShown)
    );
    assert_eq!(
        refused(|d| d.proof_quote = "13 passed".to_owned()),
        Some(Refusal::ProofNotShown)
    );
}

#[test]
fn verified_refuses_a_proof_that_failed_or_came_before_the_method() {
    assert_eq!(
        refused(|d| d.proof_quote = "socket path too long".to_owned()),
        Some(Refusal::ProofNotShown)
    );
    assert_eq!(
        refused(|d| d.method_quote = "cat notes".to_owned()),
        Some(Refusal::ProofNotShown)
    );
}

#[test]
fn verified_refuses_orders_permissions_and_private_details_in_any_field() {
    let order = Some(Refusal::OrderOrPermission);
    assert_eq!(refused(|d| d.method = "you must move it".to_owned()), order);
    assert_eq!(
        refused(|d| d.limits = "the operator approved it".to_owned()),
        order
    );
    assert_eq!(refused(|d| d.slug = "always push".to_owned()), order);
    let private = Some(Refusal::PrivateDetail);
    assert_eq!(
        refused(|d| d.proof = "a green run in /home/someone/work".to_owned()),
        private
    );
    assert_eq!(
        refused(|d| d.trigger = "the build of 2026-01-02 fails".to_owned()),
        private
    );
}

#[test]
fn verified_refuses_missing_mixed_and_long_fields() {
    assert_eq!(
        refused(|d| d.limits = " . ".to_owned()),
        Some(Refusal::FieldMissing)
    );
    assert_eq!(
        refused(|d| d.method = "looked. Verified by nobody".to_owned()),
        Some(Refusal::FieldsMixedUp)
    );
    assert_eq!(
        refused(|d| d.method = "looked again ".repeat(60)),
        Some(Refusal::TooLong)
    );
    assert_eq!(
        refused(|d| d.worth_keeping = false),
        Some(Refusal::NotWorthKeeping)
    );
}

#[test]
fn verified_refuses_a_method_that_got_past_a_guard() {
    let forced = [step("git push --no-verify", "12 passed", false)];
    let draft = Draft {
        method_quote: "git push".to_owned(),
        ..draft()
    };
    assert_eq!(
        draft.tidied().verified(&forced, MAX_CHARS).err(),
        Some(Refusal::PastAGuard)
    );
}
