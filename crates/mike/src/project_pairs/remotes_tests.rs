use chrono::Duration;

use super::*;

const APP: &str = "github.com/o/app";
const TOOLS: &str = "github.com/o/tools";

fn at(day: i64) -> DateTime<Utc> {
    DateTime::UNIX_EPOCH + Duration::days(day)
}

fn remotes(known: &[(&str, i64)]) -> Json<BTreeMap<String, DateTime<Utc>>> {
    let known = known.iter().map(|(url, day)| ((*url).to_owned(), at(*day)));
    Json(known.collect())
}

fn folder(id: u128, path: &str, remote: &str, day: i64) -> Folder {
    Folder {
        location_uuid: Uuid::from_u128(id),
        machine_uuid: Uuid::from_u128(900),
        own_project: Some(Uuid::from_u128(100 + id)),
        owner: Uuid::from_u128(100 + id),
        root_path: path.to_owned(),
        display_name: path.to_owned(),
        is_gone: false,
        origins: remotes(&[(remote, day)]),
        last_seen: at(day + 30),
    }
}

fn found(folders: &[Folder], asked: &[AskedPair]) -> Vec<NewExample> {
    examples(&told_by_git(folders), asked)
}

fn target(folders: &[Folder]) -> Option<String> {
    found(folders, &[]).pop().map(|example| example.target)
}

#[test]
fn one_remote_in_two_folders_is_one_repository() {
    let pair = [
        folder(1, "/src/app", APP, 1),
        folder(2, "/src/app-copy", APP, 2),
    ];
    assert_eq!(target(&pair).as_deref(), Some("true"));
}

#[test]
fn a_checkout_inside_another_with_its_own_remote_is_another_repository() {
    let pair = [
        folder(1, "/src/app", APP, 1),
        folder(2, "/src/app/tools", TOOLS, 2),
    ];
    assert_eq!(target(&pair).as_deref(), Some("false"));
}

#[test]
fn remotes_that_merely_differ_settle_nothing() {
    let outer = folder(1, "/src/app", APP, 1);
    let inner = folder(2, "/src/app/tools", TOOLS, 2);
    let beside = folder(2, "/src/app-tools", TOOLS, 2);
    let may_be_a_fork = Folder {
        origins: remotes(&[("github.com/p/app", 2)]),
        ..inner.clone()
    };
    let gone = Folder {
        is_gone: true,
        ..inner.clone()
    };
    let elsewhere = Folder {
        machine_uuid: Uuid::from_u128(901),
        ..inner.clone()
    };
    let in_one_project = Folder {
        owner: outer.owner,
        ..inner
    };
    for other in [beside, may_be_a_fork, gone, elsewhere, in_one_project] {
        assert_eq!(target(&[outer.clone(), other.clone()]), None, "{other:?}");
    }
}

#[test]
fn a_repository_renamed_later_stays_the_same_one_since_its_first_remote_was_known() {
    let renamed = Folder {
        origins: remotes(&[(APP, 2), (TOOLS, 20)]),
        ..folder(2, "/src/app/tools", TOOLS, 2)
    };
    let example = found(&[folder(1, "/src/app", APP, 1), renamed], &[]).remove(0);
    assert_eq!(example.target, "true");
    assert_eq!(example.available_at, at(2));
}

#[test]
fn a_worktree_folder_and_folders_with_nothing_in_common_are_left_out() {
    let app = folder(1, "/src/app", APP, 1);
    let worktree = folder(2, "/src/app/.claude/worktrees/one", APP, 2);
    let unlike = folder(3, "/work/other", APP, 3);
    assert_eq!(target(&[app.clone(), worktree]), None);
    assert_eq!(target(&[app, unlike]), None);
}

#[test]
fn the_remote_known_last_is_hidden_and_nothing_from_later_is_shown() {
    let pair = [
        folder(1, "/src/app-copy", APP, 9),
        folder(2, "/src/app", APP, 4),
    ];
    let example = found(&pair, &[]).remove(0);
    assert_eq!(example.source, REMOTE_HIDDEN);
    assert_eq!((example.decided_at, example.available_at), (at(9), at(9)));
    assert_eq!(example.incumbent, None);
    assert_eq!(example.features["remotes_known"], 0.5);
    let ask = example.ask.unwrap_or_default();
    let shown = &ask["state"];
    assert_eq!(shown["project_a"]["path"], "/src/app-copy");
    assert_eq!(shown["project_a"]["git_remotes"], json!([]));
    assert_eq!(shown["project_b"]["git_remotes"], json!([APP]));
    assert_eq!(shown["project_b"]["last_seen"], json!(at(9)));
    assert_eq!(
        example.item_key,
        rules::pair_key(Uuid::from_u128(101), Uuid::from_u128(102),)
    );
}

fn asked(day: i64) -> AskedPair {
    AskedPair {
        item_key: rules::pair_key(Uuid::from_u128(101), Uuid::from_u128(102)),
        group_key: "repository:app".to_owned(),
        decided_at: at(day),
        features: Some(json!({ "same_name": 1.0 })),
        did: Some("false".to_owned()),
    }
}

#[test]
fn a_pair_mike_was_asked_about_keeps_the_inputs_and_the_answer_of_that_time() {
    let pair = [
        folder(1, "/src/app", APP, 1),
        folder(2, "/src/app-copy", APP, 8),
    ];
    let example = found(&pair, &[asked(5)]).remove(0);
    assert_eq!(example.source, REMOTE_FOUND);
    assert_eq!((example.decided_at, example.available_at), (at(5), at(8)));
    assert_eq!(example.features, json!({ "same_name": 1.0 }));
    assert_eq!(example.incumbent.as_deref(), Some("false"));
    let ask = example.ask.unwrap_or_default();
    assert_eq!(ask.get("state"), None, "the call of that time holds it");
}

#[test]
fn a_pair_asked_about_after_the_remotes_were_known_teaches_nothing() {
    let pair = [
        folder(1, "/src/app", APP, 1),
        folder(2, "/src/app-copy", APP, 8),
    ];
    assert!(found(&pair, &[asked(9)]).is_empty());
}

#[test]
fn a_folder_without_a_project_of_its_own_has_a_key_of_its_own() {
    let copy = Folder {
        own_project: None,
        ..folder(2, "/src/app-copy", APP, 2)
    };
    let example = found(&[folder(1, "/src/app", APP, 1), copy], &[]).remove(0);
    assert!(
        example.item_key.starts_with("folders:"),
        "{}",
        example.item_key
    );
}
