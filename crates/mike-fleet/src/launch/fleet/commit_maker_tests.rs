use chrono::Utc;

use super::*;
use crate::change_record::watch::Git;
use crate::change_record::watch::refs::{commit_seat, pushed_seat};
use crate::launch::fleet::check::Verdict;
use crate::launch::fleet::commit_landed::record;
use crate::launch::fleet::commit_landed::tests::{Fixture, RUN, SEAT, fixture};
use crate::launch::fleet::commit_tests::scratch_seated;
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::events::CommitLanded;
use crate::launch::fleet::gate_blame::{Blame, blame_with};
use crate::launch::fleet::{check_proof, tell_commits, tell_reference};
use crate::store::persistence::fleet::TreeCheckRow;

fn by(session: u128, seat: &str) -> Option<Maker> {
    Some(Maker {
        session: Uuid::from_u128(session),
        seat: Some(seat.to_string()),
    })
}

fn line(session: u128, seat: &str) -> String {
    format!("Fleet-Seat: {seat} ({})", Uuid::from_u128(session))
}

#[test]
fn an_old_line_gives_the_seat_and_the_session_and_a_line_without_one_gives_nobody() {
    let session = Uuid::from_u128(7);
    let log = format!(
        "aaaa\u{1f}db-dev-M ({session})\n\u{1e}\nbbbb\u{1f}\u{1e}\ncccc\u{1f}someone without a session\u{1e}\ndddd\u{1f}ui-T2 ({session})\u{1d}db-dev-M ({session})\u{1e}\n"
    );
    let read: Vec<(String, Option<Maker>)> = from_old_lines(&log)
        .into_iter()
        .map(|commit| (commit.sha, commit.maker))
        .collect();
    assert_eq!(
        read,
        vec![
            ("aaaa".to_string(), by(7, "db-dev-M")),
            ("bbbb".to_string(), None),
            ("cccc".to_string(), None),
            ("dddd".to_string(), by(7, "ui-T2")),
        ]
    );
}

async fn commit_saying(f: &Fixture, message: &str) -> anyhow::Result<String> {
    f.said(&["commit", "-q", "--allow-empty", "-m", message])
        .await?;
    f.said(&["rev-parse", "HEAD"]).await
}

async fn recorded_as(
    f: &Fixture,
    sha: &str,
    (session, seat): (u128, Option<&str>),
) -> anyhow::Result<()> {
    let landed = CommitLanded {
        sha: sha.to_string(),
        seat: seat.map(str::to_string),
        verified: None,
    };
    record(&f.persist, RUN, ("M", Uuid::from_u128(session)), landed)
        .await
        .map_err(anyhow::Error::msg)
}

type Whose = Vec<(String, Option<Maker>)>;

async fn a_commit_of_each_kind(f: &Fixture) -> anyhow::Result<Whose> {
    let recorded = commit_saying(f, "recorded").await?;
    recorded_as(f, &recorded, (1, Some("a"))).await?;
    let both = commit_saying(f, &format!("both\n\n{}", line(2, "b"))).await?;
    recorded_as(f, &both, (3, Some("c"))).await?;
    let nameless = commit_saying(f, &format!("nameless\n\n{}", line(4, "d"))).await?;
    recorded_as(f, &nameless, (4, None)).await?;
    let only_a_line = commit_saying(f, &format!("line\n\n{}", line(5, "e"))).await?;
    let nobodys = commit_saying(f, "nobody's").await?;
    Ok(vec![
        (recorded, by(1, "a")),
        (both, by(3, "c")),
        (nameless, by(4, "d")),
        (only_a_line, by(5, "e")),
        (nobodys, None),
    ])
}

#[tokio::test]
async fn the_record_says_who_made_a_commit_and_the_old_line_stands_in_where_it_is_silent()
-> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let expected = a_commit_of_each_kind(&f).await?;
    let persist = Some(&f.persist);
    let found: Whose = made(persist, &f.repo, &["--reverse", "-n", "5"])
        .await?
        .into_iter()
        .map(|commit| (commit.sha, commit.maker))
        .collect();
    assert_eq!(found, expected);
    let recorded = &expected[0].0;
    assert_eq!(maker(persist, &f.repo, recorded).await?, by(1, "a"));
    assert_eq!(maker(None, &f.repo, recorded).await?, None);
    f.db.cleanup().await
}

fn with_its_seat(f: &Fixture) -> FleetDefinition {
    let mut def = f.def.clone();
    if let Some(task) = def.tasks.get_mut("M") {
        task.seat = Some(SEAT.into());
        task.session = Some(f.session.to_string());
    }
    def
}

async fn the_change_record_names_the_seat(
    f: &Fixture,
    base: &str,
    sha: &str,
) -> anyhow::Result<()> {
    let checkout = Git::new(f.repo.clone());
    let commit = commit_seat(&f.persist, &checkout, sha).await?;
    assert_eq!(commit, Some(f.session));
    let push = pushed_seat(&f.persist, &checkout, Some(base), sha).await?;
    assert_eq!(push, Some(f.session));
    Ok(())
}

async fn the_check_names_the_seat(f: &Fixture, sha: &str) {
    let seated = scratch_seated(f.session);
    let next = check_proof::next_commit(&f.persist, &f.def, &seated, sha, sha).await;
    assert_eq!(next.as_deref(), Some(sha));
}

async fn the_gate_names_the_seat(f: &Fixture, base: &str, sha: &str) -> anyhow::Result<()> {
    let readers = (Some(&f.persist), None);
    let failure = "mine/a.txt: broken";
    let blamed = blame_with(readers, &with_its_seat(f), Some(base), sha, failure).await?;
    let Some(Blame::Suspects(suspects)) = &blamed else {
        anyhow::bail!("the gate names no suspect: {blamed:?}");
    };
    assert_eq!(suspects[0].seat, SEAT);
    assert_eq!(suspects[0].commit, sha);
    Ok(())
}

async fn the_notices_name_the_seat(f: &Fixture, sha: &str) -> anyhow::Result<()> {
    let persist = Some(&f.persist);
    let since = Some(Utc::now() - chrono::Duration::hours(1));
    let told = tell_commits::read(persist, &with_its_seat(f), since).await;
    let told = told.unwrap_or_default();
    let commit = told.iter().find(|commit| commit.sha == sha);
    assert_eq!(
        commit.map(|commit| (commit.seat.as_str(), commit.session)),
        Some((SEAT, f.session))
    );
    let committed = tell_reference::committed_seats(persist, &f.repo, since).await;
    assert!(committed.is_some_and(|seats| seats.contains(SEAT)));
    Ok(())
}

async fn every_reader_names_the_seat(f: &Fixture, base: &str, sha: &str) -> anyhow::Result<()> {
    the_change_record_names_the_seat(f, base, sha).await?;
    the_check_names_the_seat(f, sha).await;
    the_gate_names_the_seat(f, base, sha).await?;
    the_notices_name_the_seat(f, sha).await
}

#[tokio::test]
async fn every_reader_names_the_seat_of_a_commit_that_does_not_name_it() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let base = f.said(&["rev-parse", "HEAD"]).await?;
    let sha = f.commit(RUN).await?.sha.unwrap_or_default();
    every_reader_names_the_seat(&f, &base, &sha).await?;
    f.db.cleanup().await
}

#[tokio::test]
async fn every_reader_names_the_seat_of_an_older_commit_by_its_line() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let base = f.said(&["rev-parse", "HEAD"]).await?;
    std::fs::write(f.dir.path().join("mine/a.txt"), "two\n")?;
    let message = format!("older\n\nFleet-Seat: {SEAT} ({})\n", f.session);
    f.said(&["commit", "-q", "-a", "-m", &message]).await?;
    let sha = f.said(&["rev-parse", "HEAD"]).await?;
    every_reader_names_the_seat(&f, &base, &sha).await?;
    f.db.cleanup().await
}

async fn the_change_record_leaves_it_out(f: &Fixture, base: &str, sha: &str) {
    let checkout = Git::new(f.repo.clone());
    let commit = commit_seat(&f.persist, &checkout, sha).await;
    assert!(commit.is_err(), "the change record leaves the commit out");
    let push = pushed_seat(&f.persist, &checkout, Some(base), sha).await;
    assert!(push.is_err(), "the change record leaves the push out");
}

async fn the_fleet_takes_it_for_nobodys_nowhere(f: &Fixture, base: &str, sha: &str) {
    let persist = Some(&f.persist);
    let since = Some(Utc::now() - chrono::Duration::hours(1));
    let blamed = blame_with((persist, None), &f.def, Some(base), sha, "broken").await;
    assert!(blamed.is_err(), "{blamed:?}");
    let told = tell_commits::read(persist, &f.def, since).await;
    assert_eq!(told, None, "no stub deadline is judged");
    let committed = tell_reference::committed_seats(persist, &f.repo, since).await;
    assert_eq!(committed, None, "no seat is called quiet");
}

#[tokio::test]
async fn while_the_record_cannot_be_read_no_reader_takes_a_commit_for_nobodys() -> anyhow::Result<()>
{
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let base = f.said(&["rev-parse", "HEAD"]).await?;
    let sha = f.commit(RUN).await?.sha.unwrap_or_default();
    f.hide_the_record().await?;
    the_change_record_leaves_it_out(&f, &base, &sha).await;
    the_fleet_takes_it_for_nobodys_nowhere(&f, &base, &sha).await;
    f.db.cleanup().await
}

async fn next_to_check(f: &Fixture, sha: &str) -> Option<String> {
    let seated = scratch_seated(f.session);
    check_proof::next_commit(&f.persist, &f.def, &seated, sha, sha).await
}

async fn checked_while_the_record_is_hidden(f: &Fixture, sha: &str) -> anyhow::Result<()> {
    f.hide_the_record().await?;
    check_proof::record(&f.persist, &f.def, sha, &passed(sha)).await;
    let next = next_to_check(f, sha).await;
    assert_eq!(next, None, "nothing is queued on it");
    f.show_the_record().await
}

#[tokio::test]
async fn a_check_whose_commit_has_no_known_maker_yet_is_looked_at_again() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let sha = f.commit(RUN).await?.sha.unwrap_or_default();
    checked_while_the_record_is_hidden(&f, &sha).await?;
    let next = next_to_check(&f, &sha).await;
    assert_eq!(next, Some(sha), "the commit was not put down as checked");
    f.db.cleanup().await
}

fn passed(sha: &str) -> Verdict {
    let now = Utc::now();
    Verdict {
        row: TreeCheckRow {
            id: 1,
            run_id: sha.to_string(),
            state: "abc".into(),
            state_after: Some("abc".into()),
            command: "make check".into(),
            started_at: now,
            finished_at: Some(now),
            exit_code: Some(0),
            output: String::new(),
            askers: vec![],
            told: vec![],
        },
        commit: sha.to_string(),
        how: "finished".into(),
    }
}
