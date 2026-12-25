use super::*;

fn owner() -> Ownership {
    Ownership {
        task: "T07".into(),
        seat: "client-developer-T07".into(),
        owned: vec!["crates/client".into()],
        shared: vec![],
        foreign: vec!["crates/sim".into()],
    }
}

fn strings(items: &[&str]) -> Vec<String> {
    items.iter().map(|s| (*s).to_string()).collect()
}

fn changed() -> Vec<String> {
    strings(&[
        "crates/client/a.rs",
        "crates/client/ui/b.rs",
        "crates/sim/c.rs",
        "tools/shot/README.md",
        "tools/shot/pixels.py",
    ])
}

fn mine(items: &[&str]) -> Recorded {
    Recorded {
        mine: strings(items),
        ..Recorded::default()
    }
}

#[test]
fn the_record_leaves_another_tasks_paths_uncommitted_and_reports_them() -> Result<(), String> {
    let recorded = mine(&["crates/client/a.rs", "crates/sim/c.rs", "gone.rs"]);
    let chosen = choose_automatic(&owner(), &changed(), &recorded)?;
    assert_eq!(
        chosen.paths,
        strings(&["crates/client/a.rs", "crates/client/ui/b.rs"])
    );
    assert!(
        chosen
            .warnings
            .iter()
            .any(|w| w.contains("`crates/sim/c.rs` belongs to another task")
                && w.contains("left uncommitted")),
        "{:?}",
        chosen.warnings
    );
    Ok(())
}

#[test]
fn a_task_file_without_a_recorded_author_is_committed_with_the_recorded_ones() -> Result<(), String>
{
    let edited_by_shell = strings(&["crates/client/a.rs", "crates/client/ui/b.rs"]);
    let chosen = choose_automatic(&owner(), &edited_by_shell, &mine(&["crates/client/a.rs"]))?;
    assert_eq!(chosen.paths, edited_by_shell);
    assert!(chosen.warnings.is_empty(), "{:?}", chosen.warnings);
    Ok(())
}

#[test]
fn changed_files_outside_every_task_without_an_author_are_named_in_one_warning()
-> Result<(), String> {
    let mut recorded = mine(&["crates/client/a.rs"]);
    recorded.others = strings(&["tools/shot/README.md"]);
    let chosen = choose_automatic(&owner(), &changed(), &recorded)?;
    assert_eq!(chosen.warnings.len(), 1, "{:?}", chosen.warnings);
    assert!(chosen.warnings[0].contains("1 changed file(s) outside task T07's files"));
    assert!(chosen.warnings[0].contains("(tools/shot/pixels.py)"));
    Ok(())
}

#[test]
fn a_task_file_another_session_changed_last_is_committed_and_a_shared_one_is_left_out()
-> Result<(), String> {
    let mut owner = owner();
    owner.shared.push("crates/client/ui/b.rs".into());
    let recorded = Recorded {
        others: strings(&["crates/client/a.rs", "crates/client/ui/b.rs"]),
        ..Recorded::default()
    };
    let both = strings(&["crates/client/a.rs", "crates/client/ui/b.rs"]);
    let chosen = choose_automatic(&owner, &both, &recorded)?;
    assert_eq!(chosen.paths, strings(&["crates/client/a.rs"]));
    assert_eq!(chosen.warnings.len(), 2, "{:?}", chosen.warnings);
    assert!(
        chosen.warnings[0].contains("`crates/client/a.rs` was last changed by another session")
    );
    assert!(chosen.warnings[1].contains("`crates/client/ui/b.rs` is a shared file"));
    assert!(chosen.warnings[1].contains("left uncommitted"));
    Ok(())
}

#[test]
fn a_record_containing_only_foreign_paths_preserves_the_exclusion_warning() {
    let foreign = strings(&["crates/sim/c.rs"]);
    let refused = choose_automatic(&owner(), &foreign, &mine(&["crates/sim/c.rs"]));
    assert!(refused.is_err_and(|why| why.contains("left uncommitted")));
}

#[test]
fn a_record_keeps_shared_and_unclaimed_paths_attributed_to_the_caller() -> Result<(), String> {
    let mut owner = owner();
    owner.shared.push("crates/sim/c.rs".into());
    let both = strings(&["crates/sim/c.rs", "tools/shot/pixels.py"]);
    let recorded = mine(&["crates/sim/c.rs", "tools/shot/pixels.py"]);
    let chosen = choose_automatic(&owner, &both, &recorded)?;
    assert_eq!(chosen.paths, both);
    assert_eq!(chosen.warnings.len(), 1);
    assert!(chosen.warnings[0].contains("tools/shot/pixels.py"));
    Ok(())
}

#[test]
fn automatic_selection_respects_foreign_subdirectories_of_an_owned_folder() {
    let mut owner = owner();
    owner.owned = strings(&["crates"]);
    let Ok(chosen) = choose_paths(&owner, &changed(), &[]) else {
        panic!("the nonoverlapping task files are selected");
    };
    assert_eq!(
        chosen.paths,
        strings(&["crates/client/a.rs", "crates/client/ui/b.rs"])
    );
    assert!(chosen.warnings[0].contains("crates/sim/c.rs"));
    let blocked = choose_paths(&owner, &strings(&["crates/sim/c.rs"]), &[]);
    assert!(blocked.is_err_and(|why| why.contains("left uncommitted")));
}

#[test]
fn an_overlapping_foreign_path_requires_naming_the_file_itself() {
    let mut owner = owner();
    owner.owned = strings(&["crates"]);
    let Ok(folder) = choose_paths(&owner, &changed(), &strings(&["crates"])) else {
        panic!("a named parent selects only nonforeign files");
    };
    assert!(!folder.paths.contains(&"crates/sim/c.rs".to_string()));
    let Ok(file) = choose_paths(&owner, &changed(), &strings(&["crates/sim/c.rs"])) else {
        panic!("an explicitly named file overrides the conflicting claim");
    };
    assert_eq!(file.paths, strings(&["crates/sim/c.rs"]));
    assert!(file.warnings[0].contains("also belongs to another task"));
}

#[test]
fn a_snapshot_regeneration_attributed_to_a_peer_cannot_be_swept_into_its_commit() {
    let mut owner = owner();
    owner.foreign.push("tests/snapshots".into());
    let mut recorded = strings(&["crates/client/a.rs"]);
    recorded.extend((0..50).map(|n| format!("tests/snapshots/mix_{n}.snap")));
    let credited = Recorded {
        mine: recorded.clone(),
        ..Recorded::default()
    };
    let Ok(chosen) = choose_automatic(&owner, &recorded, &credited) else {
        panic!("the caller's own source file is selected");
    };
    assert_eq!(chosen.paths, strings(&["crates/client/a.rs"]));
    assert_eq!(chosen.warnings.len(), 50);
    for (n, warning) in chosen.warnings.iter().enumerate() {
        assert!(warning.contains(&format!("tests/snapshots/mix_{n}.snap")));
        assert!(warning.contains("left uncommitted"));
    }
}

#[test]
fn a_named_folder_takes_every_changed_file_under_it() {
    let Ok(new_folder) = choose_paths(&owner(), &changed(), &strings(&["tools/shot/"])) else {
        panic!("a folder of new files is committed by naming it");
    };
    assert_eq!(
        new_folder.paths,
        strings(&["tools/shot/README.md", "tools/shot/pixels.py"])
    );
    assert!(new_folder.warnings.is_empty(), "{:?}", new_folder.warnings);
}

#[test]
fn a_named_folder_leaves_out_what_belongs_to_another_task_and_says_so() {
    let Ok(wide) = choose_paths(&owner(), &changed(), &strings(&["crates"])) else {
        panic!("the seat's own files under the folder are committed");
    };
    assert_eq!(
        wide.paths,
        strings(&["crates/client/a.rs", "crates/client/ui/b.rs"])
    );
    assert_eq!(wide.warnings.len(), 1);
    assert!(
        wide.warnings[0].starts_with(
            "`crates` is a folder; 1 changed file(s) under it belong to another task and are not in the commit (crates/sim/c.rs)"
        ),
        "{}",
        wide.warnings[0]
    );
    let Ok(named) = choose_paths(&owner(), &changed(), &strings(&["crates/sim/c.rs"])) else {
        panic!("a file named itself is committed whoever owns it");
    };
    assert_eq!(named.paths, strings(&["crates/sim/c.rs"]));
    assert!(named.warnings[0].contains("not one of task T07's files"));
}

#[test]
fn a_folder_with_nothing_changed_under_it_is_not_a_commit() {
    let nothing = choose_paths(&owner(), &changed(), &strings(&["docs/"]));
    assert_eq!(
        nothing,
        Err("none of the named paths has changed: docs/".to_string())
    );
    let Ok(both) = choose_paths(
        &owner(),
        &changed(),
        &strings(&["crates/client/a.rs", "crates/client"]),
    ) else {
        panic!("a file and its folder named together are one commit");
    };
    assert_eq!(
        both.paths,
        strings(&["crates/client/a.rs", "crates/client/ui/b.rs"])
    );
}

#[test]
fn a_file_a_running_session_changed_last_is_left_out_and_named() -> Result<(), String> {
    let both = strings(&["crates/client/a.rs", "crates/client/b.rs"]);
    let recorded = Recorded {
        mine: strings(&["crates/client/b.rs"]),
        others: strings(&["crates/client/a.rs"]),
        others_running: strings(&["crates/client/a.rs"]),
    };
    let chosen = choose_automatic(&owner(), &both, &recorded)?;
    assert_eq!(chosen.paths, strings(&["crates/client/b.rs"]));
    assert!(
        chosen
            .warnings
            .iter()
            .any(|w| w.contains("`crates/client/a.rs`") && w.contains("still running")),
        "{:?}",
        chosen.warnings
    );
    Ok(())
}
