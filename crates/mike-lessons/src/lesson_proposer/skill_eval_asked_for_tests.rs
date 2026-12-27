use super::*;

#[test]
fn a_skill_is_asked_for_by_its_command_or_when_it_is_called_a_skill() {
    for message in [
        "/deploy the proxy",
        "please run /deploy now",
        "use the deploy skill on the proxy",
        "load the skill `deploy` first",
        "Use the Deploy skill.",
        "use kit:deploy skill",
    ] {
        assert!(asks_for(message, "kit:deploy"), "{message}");
    }
}

#[test]
fn an_ordinary_word_a_path_or_part_of_a_name_is_no_request() {
    for message in [
        "deploy the proxy",
        "how is the deploy going",
        "look at scripts/deploy and /deploy/config",
        "the deploy-everywhere skill is broken",
        "these skills deploy things",
    ] {
        assert!(!asks_for(message, "deploy"), "{message}");
    }
    assert!(!asks_for("the fleet is stuck", "fleet"));
}

#[test]
fn talk_about_a_skill_is_no_request_for_it() {
    for message in [
        "the deploy skill is broken, fix it",
        "update the deploy skill so it names the port",
        "how do I use the deploy skill?",
        "what does /deploy do",
        "see /deploy",
        "there is a problem with the deploy skill",
        "what's wrong when you run the deploy skill",
        "if you use the deploy skill it fails",
    ] {
        assert!(!asks_for(message, "deploy"), "{message}");
    }
    assert!(asks_for("can you use the deploy skill for this?", "deploy"));
}

#[test]
fn a_refused_skill_is_not_asked_for() {
    for message in [
        "don't use the deploy skill",
        "do it without the deploy skill",
        "never run /deploy here",
        "You shouldn't have used the deploy skill",
    ] {
        assert!(!asks_for(message, "deploy"), "{message}");
    }
    assert!(asks_for("That is not done. Use the deploy skill", "deploy"));
}

#[test]
fn a_message_that_asks_for_two_skills_settles_neither() {
    let skills = ["phone", "deploy", "desk"];
    let one = only_one_asked_for("use the phone skill", skills.into_iter());
    assert_eq!(one, Some("phone"));
    let two = only_one_asked_for("use the phone skill, then /deploy", skills.into_iter());
    assert_eq!(two, None);
}
