use super::check_tests::{candidate_files, names_in, test_names};
use super::task_diff::patch_of;

#[test]
fn candidate_files_take_test_files_from_the_command_and_the_changed_tests() {
    let files = candidate_files(
        "mise exec -- bun test test/classify.test.ts test/version.test.ts --reporter=dots",
        &[
            "\"none\"".to_owned(),
            "crates/a/src/lib.rs (added three tests)".to_owned(),
        ],
    );
    assert_eq!(
        files,
        vec![
            "test/classify.test.ts".to_owned(),
            "test/version.test.ts".to_owned(),
            "crates/a/src/lib.rs".to_owned(),
        ]
    );
}

#[test]
fn names_in_finds_quoted_cases_and_marked_functions() {
    let source = r#"
describe("status", () => {
  test("names the release and next version", async () => {});
  it.skip('skips nothing', () => {});
});
#[test]
fn config_rejects_bad_input() {}
fn helper() {}
pub fn parses_web_test() {}
def test_counts_rows():
"#;
    assert_eq!(
        names_in(source),
        vec![
            "status",
            "names the release and next version",
            "skips nothing",
            "config_rejects_bad_input",
            "parses_web_test",
            "test_counts_rows",
        ]
    );
}

#[tokio::test]
async fn a_reported_commit_that_reads_as_an_option_gives_nothing_and_writes_nothing()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("repo");
    std::fs::create_dir(&repo)?;
    let made = tokio::process::Command::new("git")
        .args(["init", "-q"])
        .arg(&repo)
        .status()
        .await?;
    anyhow::ensure!(made.success());
    let commit = format!("--output={}/written", dir.path().display());
    let repo = repo.to_string_lossy();

    assert_eq!(patch_of(&repo, &commit, 100).await, "");
    assert!(
        test_names(&repo, &commit, &["lib.rs".to_owned()])
            .await
            .is_empty()
    );

    assert_eq!(std::fs::read_dir(dir.path())?.count(), 1);
    Ok(())
}
