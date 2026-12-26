use super::*;

fn step(input: &str, output: &str) -> CapturedStep {
    CapturedStep {
        tool: "Bash".to_owned(),
        input: input.to_owned(),
        output: output.to_owned(),
        failed: false,
    }
}

#[test]
fn evidence_leaves_out_calls_that_open_credentials_and_scrubs_the_rest() {
    let key = format!("sk-{}", "a1B2".repeat(6));
    let private_key = "-----BEGIN PRIVATE KEY-----\nabc";
    let evidence = Evidence::new(
        Some(&format!("use {key} {private_key}")),
        Some(private_key),
        &[
            step("cat .env", "NAME=value"),
            step("show file", private_key),
            step(private_key, "wrote file"),
            step("run the check", &format!("12 passed with {key}")),
        ],
    );
    assert_eq!(evidence.steps.len(), 1);
    let shown = evidence.render(400);
    assert!(shown.contains("12 passed"));
    assert!(!shown.contains(&key));
    assert!(!shown.contains("NAME=value"));
    assert!(!shown.contains("PRIVATE KEY"));
    assert!(!shown.contains("abc"));
}

#[test]
fn clip_keeps_the_start_and_more_of_the_end() {
    let text = format!("start{}end", "ü".repeat(1_000));
    let clipped = clip(&text, 90);
    assert!(clipped.starts_with("start"));
    assert!(clipped.ends_with("end"));
    assert_eq!(clipped.chars().count(), 90 + CUT.chars().count());
    assert_eq!(clip("short", 90), "short");
}

#[test]
fn a_run_that_reports_failures_counts_as_failed_though_the_call_succeeded() {
    for (output, failed) in [
        ("test result: FAILED. 140 passed; 3 failed; 0 ignored", true),
        ("2 failed, 40 passed in 3.1s", true),
        ("--- FAIL: TestPorts (0.00s)", true),
        ("test result: ok. 140 passed; 0 failed; 0 ignored", false),
        ("10 passed", false),
    ] {
        let evidence = Evidence::new(None, None, &[step("run the check", output)]);
        let read: Vec<bool> = evidence.steps.iter().map(|step| step.failed).collect();
        assert_eq!(read, [failed], "{output}");
    }
}
