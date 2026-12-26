use chrono::Utc;

use super::*;

fn project(path: &str, remote: Option<&str>) -> MergeCandidate {
    MergeCandidate {
        id: 1,
        project_uuid: Uuid::new_v4(),
        project_path: path.to_owned(),
        display_name: String::new(),
        last_seen: Utc::now(),
        origin_urls: remote.map(str::to_owned).into_iter().collect(),
    }
}

#[test]
fn one_repository_has_one_remote_however_it_is_written() {
    for url in [
        "git@github.com:Temet-AI/mike.git",
        "https://github.com/temet-ai/mike",
        "https://token@github.com/temet-ai/mike.git/",
        "ssh://git@github.com/temet-ai/mike.git",
    ] {
        assert_eq!(canonical_remote(url), "github.com/temet-ai/mike", "{url}");
    }
    assert_ne!(
        canonical_remote("git@github.com:someone/mike.git"),
        canonical_remote("git@github.com:temet-ai/mike.git"),
        "a fork is another repository"
    );
}

#[test]
fn a_shared_remote_settles_a_pair_in_folders_with_nothing_in_common() {
    let a = project("/home/a/code", Some("git@github.com:o/r.git"));
    let b = project("/work/other", Some("https://github.com/o/r"));
    assert!(matches!(
        settled(&a, &b),
        Some(Settled::Same {
            rule: "one_remote",
            ..
        })
    ));
    assert_eq!(strength(&a, &b), u8::MAX);
}

#[test]
fn a_worktree_folder_belongs_to_its_repository_and_a_folder_of_projects_to_none() {
    let main = project("/src/app", None);
    let tree = project("/src/app/.claude/worktrees/fix", None);
    assert!(matches!(
        settled(&tree, &main),
        Some(Settled::Same {
            rule: "worktree_folder",
            ..
        })
    ));
    let parent = project("/src", None);
    assert_eq!(settled(&parent, &main), None);
    assert_eq!(strength(&parent, &main), 1);
}

#[test]
fn known_remotes_that_differ_settle_it_too() {
    let a = project("/src/app", Some("git@github.com:o/app.git"));
    let b = project("/src/app/tools", Some("git@github.com:o/tools.git"));
    let other = Settled::Different {
        rule: "other_remotes",
    };
    assert_eq!(settled(&a, &b), Some(other));
    assert_eq!(strength(&a, &b), 0);
    let unknown = project("/src/app-copy", None);
    assert_eq!(settled(&a, &unknown), None);
    assert_eq!(strength(&a, &unknown), 2);
}

#[test]
fn a_pair_has_one_key_in_either_order() {
    let (a, b) = (Uuid::from_u128(1), Uuid::from_u128(2));
    assert_eq!(pair_key(a, b), pair_key(b, a));
}
