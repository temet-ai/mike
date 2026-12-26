use super::Said;

const RULE: &str = "Always run the narrow checks before the full suite.";

#[test]
fn states_prompt_that_gives_the_whole_rule_is_true() {
    for prompt in [
        "run the narrow checks before the full suite",
        "Fix the parser. Run the narrow check before the full suite, then report.",
        "- fix the parser\n- run the narrow checks before the full suite",
    ] {
        assert!(Said::of(prompt).states(RULE), "{prompt}");
    }
}

#[test]
fn states_prompt_that_leaves_out_or_turns_a_part_is_false() {
    for prompt in [
        "",
        "run the narrow checks",
        "run the full suite before the narrow checks",
        "do not run the narrow checks before the full suite",
        "run the narrow checks before the full suite only on a release",
        "run the narrow checks\nbefore the full suite",
        "should I run the narrow checks before the full suite?",
    ] {
        assert!(!Said::of(prompt).states(RULE), "{prompt}");
    }
}

#[test]
fn states_words_put_into_or_before_the_rule_change_it() {
    let never = "Never delete the production database";
    assert!(Said::of("don't delete the production database").states(never));
    assert!(!Said::of("Never hesitate to delete the production database").states(never));
    let after = "Delete the scratch database after the run";
    assert!(!Said::of("hesitate to delete the scratch database after the run").states(after));
}

#[test]
fn states_needs_every_sentence_of_the_rule() {
    let rule = "Build through the wrapper script. Never retry a failed build.";
    let both = "Build through the wrapper script; don't retry a failed build.";
    assert!(Said::of(both).states(rule));
    assert!(!Said::of("Build through the wrapper script.").states(rule));
}

#[test]
fn states_rule_of_too_few_words_is_false() {
    assert!(!Said::of("pin the browser version").states("pin the browser version"));
}
