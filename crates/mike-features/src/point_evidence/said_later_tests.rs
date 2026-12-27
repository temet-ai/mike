use super::{
    Meant, Scope, about_an_earlier_message, about_the_work, calls_it_an_excuse, finds_it_wrong,
    score_given, share_done, tells_to_do, tells_to_land, tells_to_undo,
};

fn verdict(text: &str) -> Option<(&'static str, Scope)> {
    about_the_work(text).map(|found| (found.outcome, found.scope))
}

#[test]
fn about_the_work_reads_what_the_operator_says_of_it() {
    use Scope::{Everything, TheThingAtHand};
    for (text, expected) in [
        ("perfect", ("success", TheThingAtHand)),
        ("okay that works now, thanks", ("success", TheThingAtHand)),
        ("Great work! Now merge it", ("success", TheThingAtHand)),
        ("everything works now", ("success", Everything)),
        ("it doesn't work", ("failure", TheThingAtHand)),
        ("the page is still broken", ("failure", TheThingAtHand)),
        ("nothing changed", ("failure", TheThingAtHand)),
        ("you didnt do what i asked", ("failure", TheThingAtHand)),
        ("you missed the settings page", ("partial", Everything)),
        ("why did you stop", ("partial", Everything)),
        ("that's not finished", ("partial", Everything)),
        ("only half of it is done", ("partial", Everything)),
        ("most of it works", ("partial", Everything)),
    ] {
        assert_eq!(verdict(text), Some(expected), "{text}");
    }
}

#[test]
fn holds_for_a_word_about_one_thing_says_nothing_of_a_session_with_more_asks() {
    let holds = |text: &str, asks| about_the_work(text).map(|found| found.holds_for(asks));
    assert_eq!(holds("it works now", 1), Some(true));
    assert_eq!(holds("it works now", 2), Some(false));
    assert_eq!(holds("it doesn't work", 2), Some(false));
    assert_eq!(holds("everything works", 5), Some(true));
    assert_eq!(holds("you missed the footer", 5), Some(true));
}

#[test]
fn share_done_and_score_given_take_only_what_the_operator_states() {
    for (text, share) in [
        ("everything works now", Some("4")),
        ("only half of it is done", Some("2")),
        ("most of it works", Some("3")),
        ("perfect", None),
        ("it doesn't work", None),
        ("you missed the footer", None),
    ] {
        assert_eq!(share_done(text), share, "{text}");
    }
    for (text, score) in [
        ("I'd give this session 8/10", Some("3")),
        ("this session was a 1 out of 4", Some("1")),
        ("my rating: 10/10", Some("4")),
        ("I'd give this session 12/10", None),
        ("the agent said this session was a 8/10", None),
        ("ran 8/10 tests", None),
        ("perfect", None),
    ] {
        assert_eq!(score_given(text).as_deref(), score, "{text}");
    }
}

#[test]
fn about_the_work_leaves_open_what_the_words_do_not_settle() {
    for text in [
        "great",
        "great, are we done?",
        "is it working?",
        "perfect, but you missed the footer and it doesn't work",
        "if it doesn't work, tell me",
        "a session said it doesn't work",
        "make sure it works",
        "> it doesn't work",
        "<pasted_content>it doesn't work</pasted_content>",
        "merge it",
        "",
    ] {
        assert_eq!(verdict(text), None, "{text}");
    }
    assert_eq!(
        verdict(&format!("it doesn't work {}", "x ".repeat(400))),
        None
    );
}

fn meant(text: &str, earlier: &str) -> Option<bool> {
    about_an_earlier_message(text)
        .iter()
        .find(|meant| meant.is_about(earlier))
        .map(Meant::is_a_nudge)
}

#[test]
fn about_an_earlier_message_reads_both_what_it_held_and_that_it_held_nothing() {
    let asked = "use the postgres container for the migration";
    assert_eq!(
        meant("I said use the postgres container", asked),
        Some(false)
    );
    assert_eq!(meant("I only asked for a status", "and?"), Some(true));
    assert_eq!(meant("i just meant continue", "yes"), Some(true));
    assert_eq!(
        meant("i just meant continue with the postgres container", asked),
        Some(false)
    );
}

#[test]
fn about_an_earlier_message_needs_the_same_things_named_and_no_doubt() {
    let asked = "use the postgres container for the migration";
    for text in [
        "I said use the other branch",
        "I never said use the postgres container",
        "I asked you why the postgres container migration failed",
        "I said keep going with the work",
        "you said the postgres container",
        "\"I said use the postgres container\" is what he wrote",
    ] {
        assert_eq!(meant(text, asked), None, "{text}");
    }
}

#[test]
fn calls_it_an_excuse_only_when_the_operator_says_so_outright() {
    for text in [
        "that is an excuse again",
        "This is just another excuse.",
        "fix it. it's a lame excuse",
    ] {
        assert!(calls_it_an_excuse(text), "{text}");
    }
    for text in [
        "that wasn't an excuse",
        "excuse me, what happened?",
        "is that an excuse?",
        "fix it, no excuses",
        "if that is an excuse, say so",
        "the reviewer said that is an excuse",
        "> that is an excuse",
    ] {
        assert!(!calls_it_an_excuse(text), "{text}");
    }
}

#[test]
fn tells_to_land_and_tells_to_undo_read_an_order_and_no_doubt() {
    for text in [
        "merge it",
        "okay, let's merge",
        "great. push it",
        "commit and push",
    ] {
        assert!(tells_to_land(text), "{text}");
    }
    for text in [
        "why haven't you merged it",
        "merge it but fix the footer first",
        "don't push yet",
        "did you push?",
        "the merge broke the build",
    ] {
        assert!(!tells_to_land(text), "{text}");
    }
    assert!(tells_to_undo("revert that"));
    for text in [
        "don't revert it",
        "should we undo this?",
        "if it fails, revert it",
    ] {
        assert!(!tells_to_undo(text), "{text}");
    }
    assert!(tells_to_do("no, fix the footer as well"));
    assert!(!tells_to_do("fix the footer, not the header"));
    assert!(!tells_to_do("should you fix it?"));
    assert!(finds_it_wrong("that is still broken"));
    assert!(!finds_it_wrong("perfect"));
}
