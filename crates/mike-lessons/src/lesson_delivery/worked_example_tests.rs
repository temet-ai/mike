use super::{Known, Now, WorkedExample, is_worked_example, words_in};

const TEXT: &str = "Previously, when a macOS test fails because the socket path is longer than SUN_LEN, \
     print the resolved path with its worktree prefix and shorten the scratch directory. \
     Verified by a passing suite. Limits: seen with one toolchain.";
const FAILING: &str = "The macOS test fails: the socket path is longer than SUN_LEN.";

fn example() -> anyhow::Result<WorkedExample> {
    WorkedExample::read(TEXT).ok_or_else(|| anyhow::anyhow!("the example does not read"))
}

fn offered(prompt: &str, last_reply: &str) -> anyhow::Result<bool> {
    let now = Now {
        prompt,
        last_reply,
        ..Now::default()
    };
    Ok(example()?.cue_met(&now.situation()).is_some())
}

#[test]
fn is_worked_example_goes_by_the_topic_prefix() {
    assert!(is_worked_example(Some("technique:socket-path")));
    assert!(!is_worked_example(Some("socket-technique:path")));
    assert!(!is_worked_example(None));
}

#[test]
fn read_text_without_every_part_is_no_example() {
    for text in [
        "Shorten the scratch directory.",
        "Previously, when a socket path is long, shorten it.",
        "Previously, when a socket path is long, shorten the folder. Verified by a passing suite.",
        "Previously, when a socket path is long, shorten the folder. Verified by . Limits: none.",
        "Previously, when a socket path is long, the socket path is long. Verified by a run. Limits: one run.",
        "Previously, when a socket path is long, shorten the folder. Verified by a run. Limits: macOS, not Linux.",
    ] {
        assert_eq!(WorkedExample::read(text), None, "{text}");
    }
}

#[test]
fn cue_met_the_named_failure_on_the_named_platform_is_offered() -> anyhow::Result<()> {
    assert!(offered(FAILING, "")?);
    assert!(offered("fix it", FAILING)?);
    assert!(offered(
        "Why does a test on my Mac fail with a socket path longer than SUN_LEN?",
        ""
    )?);
    Ok(())
}

#[test]
fn cue_met_missing_wrong_or_mixed_platform_is_not_offered() -> anyhow::Result<()> {
    for prompt in [
        "The test fails: the socket path is longer than SUN_LEN.",
        "The Linux test fails: the socket path is longer than SUN_LEN.",
        "The test fails on macOS and Linux: the socket path is longer than SUN_LEN.",
    ] {
        assert!(!offered(prompt, "")?, "{prompt}");
    }
    Ok(())
}

#[test]
fn cue_met_without_the_exact_name_is_not_offered() -> anyhow::Result<()> {
    assert!(!offered(
        "The macOS test fails: the socket path is longer than expected.",
        ""
    )?);
    assert!(!offered("Run the build on macOS", "")?);
    Ok(())
}

#[test]
fn cue_met_denied_or_settled_failure_is_not_offered() -> anyhow::Result<()> {
    for prompt in [
        "No macOS test fails because the socket path is longer than SUN_LEN.",
        "The macOS test doesn't fail; the socket path is not longer than SUN_LEN.",
    ] {
        assert!(!offered(prompt, "")?, "{prompt}");
    }
    let settled = format!("{FAILING} I shortened the folder and the suite passes.");
    assert!(!offered("commit it", &settled)?);
    assert!(!offered(&format!("{FAILING} That is fixed, go on."), "")?);
    Ok(())
}

#[test]
fn cue_met_a_trigger_that_denies_needs_a_denial() -> anyhow::Result<()> {
    let text = "Previously, when a service does not answer its health check, read the unit log. \
                Verified by a restart. Limits: one service.";
    let example = WorkedExample::read(text).ok_or_else(|| anyhow::anyhow!("does not read"))?;
    let met = |prompt| {
        let now = Now {
            prompt,
            ..Now::default()
        };
        example.cue_met(&now.situation()).is_some()
    };
    assert!(met("The service doesn't answer its health check"));
    assert!(!met("The service answers its health check"));
    Ok(())
}

#[test]
fn method_is_known_from_a_mention_and_stated_by_half() -> anyhow::Result<()> {
    let example = example()?;
    let shortened = words_in(&["I shorten the scratch folder now"]);
    assert!(example.method_is(Known::Mentioned, &shortened));
    assert!(!example.method_is(Known::Stated, &shortened));
    assert!(!example.method_is(Known::Mentioned, &words_in(&[FAILING])));
    assert!(example.method_is_stated_in(
        "Print the resolved path and shorten the scratch directory before a socket test"
    ));
    Ok(())
}
