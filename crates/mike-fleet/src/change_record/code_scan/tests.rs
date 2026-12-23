use anyhow::{Context, Result};

use super::{Poster, fill, scan_change};
use crate::change_record::watch::Git;
use crate::store::persistence::change_record::code_scan::{NewCodeScan, NewFinding, PendingChange};

async fn repo_with(files: &[(&str, &str)]) -> Result<(tempfile::TempDir, Git, Vec<String>)> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().to_str().context("path")?.to_string();
    let git = Git::new(root.clone());
    git.run(&["init", "-q"]).await?;
    let mut shas = Vec::new();
    for (name, text) in files {
        std::fs::write(dir.path().join(name), text)?;
        let out = git.run(&["hash-object", "-w", name]).await?;
        shas.push(String::from_utf8(out)?.trim().to_string());
    }
    Ok((dir, git, shas))
}

fn rules() -> Result<&'static mike_code::RuleSet> {
    mike_code::RuleSet::builtin().map_err(|err| anyhow::anyhow!("{err}"))
}

fn active() -> Result<super::ActiveRules> {
    Ok(super::ActiveRules::Builtin(rules()?))
}

#[tokio::test]
async fn an_edit_records_only_the_findings_it_added() -> Result<()> {
    let (_dir, git, shas) = repo_with(&[
        ("old.rs", "fn a() -> P { std::env::temp_dir() }\n"),
        (
            "new.rs",
            "fn a() -> P { std::env::temp_dir() }\nfn b(c: C) -> C { c.danger_accept_invalid_certs(true) }\n",
        ),
    ])
    .await?;
    let change = PendingChange {
        id: 7,
        path: "src/lib.rs".to_string(),
        before_sha: Some(shas[0].clone()),
        after_sha: Some(shas[1].clone()),
    };
    let record = scan_change(&git, active()?, git.root(), &change).await;
    assert_eq!(record.error, None);
    assert_eq!(record.language.as_deref(), Some("rust"));
    assert_eq!((record.findings_before, record.findings_after), (1, 2));
    let added: Vec<&str> = record.added.iter().map(|f| f.rule_id.as_str()).collect();
    assert_eq!(added, vec!["rust-tls-verification-off"]);
    assert_eq!(record.present.len(), 2);
    Ok(())
}

#[tokio::test]
async fn a_deleted_file_and_an_unknown_blob_are_recorded_not_dropped() -> Result<()> {
    let (_dir, git, _) = repo_with(&[]).await?;
    let deleted = PendingChange {
        id: 1,
        path: "a.rs".to_string(),
        before_sha: Some("abc".to_string()),
        after_sha: None,
    };
    let record = scan_change(&git, active()?, git.root(), &deleted).await;
    assert_eq!(record.skipped.as_deref(), Some("deleted"));
    let missing = PendingChange {
        after_sha: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
        ..deleted
    };
    let record = scan_change(&git, active()?, git.root(), &missing).await;
    assert!(record.error.is_some());
    Ok(())
}

#[tokio::test]
async fn a_file_over_the_store_limit_is_skipped_and_is_no_error() -> Result<()> {
    let (dir, git, _) = repo_with(&[]).await?;
    let file = std::fs::File::create(dir.path().join("big.pdf"))?;
    file.set_len(crate::change_record::watch::git::STORE_LIMIT + 1)?;
    let change = PendingChange {
        id: 1,
        path: "big.pdf".to_string(),
        before_sha: None,
        after_sha: Some("0123456789abcdef0123456789abcdef01234567".to_string()),
    };
    let record = scan_change(&git, active()?, git.root(), &change).await;
    assert_eq!(record.skipped.as_deref(), Some("too_large"));
    assert_eq!(record.error, None);
    Ok(())
}

#[test]
fn a_file_without_a_grammar_is_skipped_with_its_reason() -> Result<()> {
    let rules = rules()?;
    let old = mike_code::scan(rules, "page.svelte", b"<p/>");
    let new = mike_code::scan(rules, "page.svelte", b"<p>{@html x}</p>");
    let mut record = NewCodeScan::default();
    fill(&mut record, &old, &new);
    assert_eq!(record.skipped.as_deref(), Some("no_grammar"));
    assert!(record.added.is_empty());
    Ok(())
}

fn ready(
    id: i64,
    session: uuid::Uuid,
) -> crate::store::persistence::change_record::code_scan::ReadyFinding {
    crate::store::persistence::change_record::code_scan::ReadyFinding {
        id,
        session,
        path: "a.rs".to_string(),
        line: 1,
        rule_id: "rust-unsafe".to_string(),
        message: "m".to_string(),
        fix: None,
    }
}

#[test]
fn findings_wait_below_an_unnamed_change_and_are_posted_once() {
    let notes = std::sync::Arc::new(mike_base::code_notes::CodeNotes::default());
    let mut poster = Poster::new(notes.clone());
    let session = uuid::Uuid::new_v4();
    poster.hand_over(vec![ready(5, session), ready(9, session)], Some(7));
    assert_eq!(
        notes
            .take_settled(
                session,
                std::time::Duration::ZERO,
                std::time::Duration::ZERO
            )
            .len(),
        2
    );
    poster.hand_over(vec![ready(9, session), ready(8, session)], None);
    let again: Vec<i64> = notes
        .take_settled(
            session,
            std::time::Duration::ZERO,
            std::time::Duration::ZERO,
        )
        .iter()
        .map(|n| n.id)
        .collect();
    assert_eq!(again, vec![8], "9 was already posted; 8 was named later");
    poster.hand_over(Vec::new(), None);
    assert!(
        notes
            .take_settled(
                session,
                std::time::Duration::ZERO,
                std::time::Duration::ZERO
            )
            .is_empty()
    );
}

#[test]
fn poster_reads_findings_only_after_a_scan_or_while_a_change_is_unnamed() {
    let notes = std::sync::Arc::new(mike_base::code_notes::CodeNotes::default());
    let mut poster = Poster::new(notes);
    let session = uuid::Uuid::new_v4();
    assert!(poster.stale(), "a new poster reads once");
    poster.hand_over(vec![ready(3, session)], None);
    assert!(!poster.stale(), "nothing new to read until a scan");
    poster.mark_stale();
    assert!(poster.stale());
    poster.hand_over(Vec::new(), Some(4));
    assert!(poster.stale(), "an unnamed change keeps it reading");
    poster.hand_over(Vec::new(), None);
    assert!(!poster.stale());
}

fn finding(severity: &str, kept: Option<&str>) -> NewFinding {
    NewFinding {
        rule_id: "r".to_string(),
        rule_source: "builtin".to_string(),
        severity: severity.to_string(),
        message: "m".to_string(),
        line: 1,
        col: 1,
        matched: "x".to_string(),
        fix: None,
        fingerprint: "f".to_string(),
        kept: kept.map(str::to_string),
    }
}

#[test]
fn a_scan_with_nothing_to_deliver_leaves_the_poster_idle() {
    assert!(!Poster::tells_a_session(&[]), "an edit with no new finding");
    assert!(
        !Poster::tells_a_session(&[finding("info", None), finding("hint", None)]),
        "severities the poster never reads"
    );
    assert!(
        !Poster::tells_a_session(&[finding("warning", Some("needed here"))]),
        "a kept finding is not posted"
    );
    assert!(Poster::tells_a_session(&[
        finding("info", None),
        finding("warning", None)
    ]));
    assert!(Poster::tells_a_session(&[finding("error", None)]));
}

#[test]
fn poster_starts_waiting_for_replies_left_by_the_last_run() {
    let notes = std::sync::Arc::new(mike_base::code_notes::CodeNotes::default());
    assert!(Poster::new(notes).awaiting_replies());
}

const NO_PRINTLN: &str = "id: no-println\nlanguage: rust\nseverity: warning\nrule:\n  pattern: println!($$$)\nmessage: Use tracing.\n";

#[tokio::test]
async fn project_rules_load_from_sgconfig_and_mike_dir_and_reload_when_changed() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().to_str().context("path")?.to_string();
    std::fs::create_dir_all(dir.path().join("lint"))?;
    std::fs::write(dir.path().join("sgconfig.yml"), "ruleDirs:\n  - lint\n")?;
    std::fs::write(dir.path().join("lint/no-println.yml"), NO_PRINTLN)?;
    let mut project = super::ProjectRules::new(rules()?);
    let active = project.for_checkout(&root).await;
    assert!(matches!(active, super::ActiveRules::Project(_)));
    let found = mike_code::scan(active.get(), "src/a.rs", b"fn a() { println!(\"x\"); }\n");
    assert!(
        found
            .findings
            .iter()
            .any(|f| f.rule_id == "no-println" && f.source == "project")
    );
    let status = super::project_rules_status();
    let mine = status
        .iter()
        .find(|s| s.checkout == root)
        .context("no status")?;
    assert_eq!(mine.files, vec!["lint/no-println.yml".to_string()]);
    assert_eq!(mine.rules, vec!["no-println".to_string()]);
    Ok(())
}

#[tokio::test]
async fn a_broken_project_rule_keeps_the_builtin_rules_and_reports_the_file() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().to_str().context("path")?.to_string();
    std::fs::create_dir_all(dir.path().join(super::project_rules::MIKE_RULE_DIR))?;
    std::fs::write(
        dir.path()
            .join(super::project_rules::MIKE_RULE_DIR)
            .join("bad.yml"),
        "id: x\nrule: [",
    )?;
    let mut project = super::ProjectRules::new(rules()?);
    let active = project.for_checkout(&root).await;
    assert!(matches!(active, super::ActiveRules::Builtin(_)));
    let status = super::project_rules_status();
    let mine = status
        .iter()
        .find(|s| s.checkout == root)
        .context("no status")?;
    assert!(mine.error.as_deref().is_some_and(|e| e.contains("bad.yml")));
    Ok(())
}

#[tokio::test]
async fn a_checkout_without_rule_files_uses_the_builtin_rules() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().to_str().context("path")?.to_string();
    let mut project = super::ProjectRules::new(rules()?);
    assert!(matches!(
        project.for_checkout(&root).await,
        super::ActiveRules::Builtin(_)
    ));
    assert!(
        super::project_rules_status()
            .iter()
            .all(|s| s.checkout != root)
    );
    Ok(())
}

const UNSAFE_TEMP: &str = "fn a() -> P { std::env::temp_dir() }\n";
const NO_TLS: &str = "fn b(c: C) -> C { c.danger_accept_invalid_certs(true) }\n";

async fn commit(git: &Git, text: &str) -> Result<String> {
    std::fs::write(git.absolute("a.rs"), text)?;
    git.run(&["add", "a.rs"]).await?;
    git.run(&[
        "-c",
        "user.name=t",
        "-c",
        "user.email=t@t",
        "commit",
        "-q",
        "-m",
        "x",
    ])
    .await?;
    blob(git).await
}

async fn blob(git: &Git) -> Result<String> {
    let out = git.run(&["hash-object", "-w", "a.rs"]).await?;
    Ok(String::from_utf8(out)?.trim().to_string())
}

struct Branches {
    _dir: tempfile::TempDir,
    main: Git,
    other: Git,
    base: String,
}

async fn two_worktrees() -> Result<Branches> {
    let dir = tempfile::tempdir()?;
    let root = dir.path().join("main");
    std::fs::create_dir(&root)?;
    let main = Git::new(root.to_str().context("path")?);
    main.run(&["init", "-q", "-b", "main"]).await?;
    let base = commit(&main, "fn z() {}\n").await?;
    let other_root = dir.path().join("other");
    let other_root = other_root.to_str().context("path")?;
    main.run(&["worktree", "add", "-q", "-b", "other", other_root])
        .await?;
    let other = Git::new(other_root);
    Ok(Branches {
        _dir: dir,
        main,
        other,
        base,
    })
}

async fn added_in(git: &Git, before: &str, after: &str) -> Result<Vec<String>> {
    let change = PendingChange {
        id: 1,
        path: "a.rs".to_string(),
        before_sha: Some(before.to_string()),
        after_sha: Some(after.to_string()),
    };
    let record = scan_change(git, active()?, git.root(), &change).await;
    assert_eq!(record.error, None);
    Ok(record.added.into_iter().map(|f| f.rule_id).collect())
}

#[tokio::test]
async fn code_a_merge_brings_in_is_not_the_merging_sessions() -> Result<()> {
    let b = two_worktrees().await?;
    commit(&b.main, UNSAFE_TEMP).await?;
    b.other.run(&["merge", "-q", "--ff-only", "main"]).await?;
    let after = blob(&b.other).await?;
    assert!(added_in(&b.other, &b.base, &after).await?.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_line_written_on_top_of_a_merge_is_the_sessions() -> Result<()> {
    let b = two_worktrees().await?;
    commit(&b.main, UNSAFE_TEMP).await?;
    b.other
        .run(&[
            "-c",
            "user.name=t",
            "-c",
            "user.email=t@t",
            "merge",
            "-q",
            "--no-commit",
            "--no-ff",
            "main",
        ])
        .await?;
    std::fs::write(b.other.absolute("a.rs"), format!("{UNSAFE_TEMP}{NO_TLS}"))?;
    let after = blob(&b.other).await?;
    assert_eq!(
        added_in(&b.other, &b.base, &after).await?,
        vec!["rust-tls-verification-off"]
    );
    Ok(())
}

#[tokio::test]
async fn an_edit_committed_before_the_scan_is_still_the_sessions() -> Result<()> {
    let b = two_worktrees().await?;
    let after = commit(&b.main, UNSAFE_TEMP).await?;
    assert_eq!(
        added_in(&b.main, &b.base, &after).await?,
        vec!["rust-temp-dir"]
    );
    Ok(())
}

#[test]
fn rule_folders_outside_the_checkout_are_left_out() -> Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let (checkout, other) = (dir.path().join("checkout"), dir.path().join("other"));
    std::fs::create_dir_all(checkout.join("lint"))?;
    std::fs::create_dir_all(checkout.join(".mike"))?;
    std::fs::create_dir_all(&other)?;
    symlink(&other, checkout.join("linked"))?;
    symlink("lint", checkout.join("renamed"))?;
    symlink(&other, checkout.join(super::project_rules::MIKE_RULE_DIR))?;
    let config = "ruleDirs:\n  - lint\n  - renamed\n  - linked\n  - ../other\n";
    std::fs::write(checkout.join("sgconfig.yml"), config)?;
    assert_eq!(
        super::project_rules::rule_dirs(&checkout),
        vec![checkout.join("lint"), checkout.join("renamed")]
    );
    std::fs::rename(checkout.join("sgconfig.yml"), other.join("sgconfig.yml"))?;
    symlink(other.join("sgconfig.yml"), checkout.join("sgconfig.yml"))?;
    assert!(super::project_rules::rule_dirs(&checkout).is_empty());
    Ok(())
}
