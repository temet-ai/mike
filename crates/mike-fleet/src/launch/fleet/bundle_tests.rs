use super::*;

#[test]
fn a_projects_own_file_wins_over_the_generic_one() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let repo = dir.path().join("repo");
    let state = dir.path().join("state");
    std::fs::create_dir_all(repo.join(".claude/fleet"))?;
    install_files(&state).map_err(anyhow::Error::msg)?;
    let repo_text = repo.to_string_lossy().into_owned();
    assert_eq!(
        resolve_file(&repo_text, &state, "rules.md")?,
        Some(state.join("rules.md"))
    );
    std::fs::write(repo.join(".claude/fleet/rules.md"), "our own rules")?;
    assert_eq!(
        resolve_file(&repo_text, &state, "rules.md")?,
        Some(repo.join(".claude/fleet/rules.md"))
    );
    assert_eq!(resolve_file(&repo_text, &state, "nothing.md")?, None);
    assert_eq!(
        resolve_contract(&repo_text, &state, ".claude/fleet/worker-contract.md")?,
        Some(state.join("worker-contract.md")),
        "a contract named by its repository path falls back to mike's copy"
    );
    Ok(())
}

#[test]
fn paths_of_a_project_whose_own_rules_are_refused_never_name_the_built_in_ones()
-> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let (repo, state) = (dir.path().join("repo"), dir.path().join("state"));
    std::fs::create_dir_all(repo.join(FLEET_DIR))?;
    install_files(&state).map_err(anyhow::Error::msg)?;
    let repo_text = repo.to_string_lossy().into_owned();
    let built_in = state.join("rules.md").to_string_lossy().into_owned();
    assert_eq!(paths_in(&repo_text, &state)?.rules, built_in);
    std::fs::write(dir.path().join("far.md"), "somebody else's rules")?;
    std::os::unix::fs::symlink(
        dir.path().join("far.md"),
        repo.join(FLEET_DIR).join("rules.md"),
    )?;
    assert!(matches!(
        paths_in(&repo_text, &state),
        Err(PathError::Outside { .. })
    ));
    Ok(())
}

#[test]
fn fleet_file_that_is_too_large_or_not_text_is_named_before_a_run() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let (repo, state) = (dir.path().join("repo"), dir.path().join("state"));
    std::fs::create_dir_all(repo.join(FLEET_DIR))?;
    let repo_text = repo.to_string_lossy().into_owned();
    let large = vec![b'a'; usize::try_from(TEXT_LIMIT)? + 1];
    for (name, bytes) in [("rules.md", &b"caf\xe9"[..]), ("own.md", &large[..])] {
        std::fs::write(repo.join(FLEET_DIR).join(name), bytes)?;
    }
    assert!(project_files_problem(&repo_text).is_some_and(|why| why.contains("rules.md")));
    assert!(resolve_contract(&repo_text, &state, ".claude/fleet/own.md").is_err());
    Ok(())
}

#[test]
fn contract_outside_the_repository_is_not_resolved_by_any_name() -> anyhow::Result<()> {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir()?;
    let (repo, state) = (dir.path().join("repo"), dir.path().join("state"));
    let fleet = repo.join(".claude/fleet");
    std::fs::create_dir_all(&fleet)?;
    install_files(&state).map_err(anyhow::Error::msg)?;
    let outside = dir.path().join("notes.md");
    std::fs::write(&outside, "not the fleet's")?;
    symlink(&outside, fleet.join("linked.md"))?;
    symlink(&outside, fleet.join("worker-contract.md"))?;
    assert_eq!(project_files_problem(&repo.to_string_lossy()), None);
    symlink(&outside, fleet.join("project.md"))?;
    std::fs::write(repo.join("AGENTS.md"), "ours")?;
    symlink("../../AGENTS.md", fleet.join("own.md"))?;
    let repo_text = repo.to_string_lossy().into_owned();
    for file in [
        outside.to_string_lossy().as_ref(),
        "../notes.md",
        ".claude/fleet/linked.md",
        ".claude/fleet/worker-contract.md",
    ] {
        assert!(
            resolve_contract(&repo_text, &state, file).is_err(),
            "{file}"
        );
        assert!(
            !contract_to_launch(&repo_text, &state, file).exists(),
            "{file}"
        );
    }
    assert!(project_files_problem(&repo_text).is_some_and(|why| why.contains("project.md")));
    assert!(read_file(&repo_text, &state, &outside).is_err());
    let own = fleet.join("own.md");
    let built_in = state.join("worker-contract.md");
    for path in [&own, &built_in] {
        let named = path.to_string_lossy();
        assert_eq!(
            resolve_contract(&repo_text, &state, &named)?.as_ref(),
            Some(path)
        );
    }
    assert_eq!(read_file(&repo_text, &state, &own)?, "ours");
    Ok(())
}

#[test]
fn installed_files_track_the_binary_and_the_script_is_executable() -> anyhow::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    install_files(&state).map_err(anyhow::Error::msg)?;
    std::fs::write(state.join("rules.md"), "stale")?;
    install_files(&state).map_err(anyhow::Error::msg)?;
    assert_eq!(
        std::fs::read_to_string(state.join("rules.md"))?,
        generic_file("rules.md").unwrap_or_default()
    );
    let mode = std::fs::metadata(state.join("outcome-checks.sh"))?
        .permissions()
        .mode();
    assert_eq!(mode & 0o111, 0o111);
    Ok(())
}

#[test]
fn the_fleet_command_is_written_once_and_a_link_or_edit_is_left_alone() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    assert!(install_command(home).map_err(anyhow::Error::msg)?);
    let path = home.join(".claude/commands/fleet.md");
    assert_eq!(std::fs::read_to_string(&path)?, COMMAND);
    std::fs::write(&path, "edited")?;
    assert!(!install_command(home).map_err(anyhow::Error::msg)?);
    assert_eq!(std::fs::read_to_string(&path)?, "edited");
    Ok(())
}

#[test]
fn a_fleet_command_link_is_replaced_only_when_its_target_is_gone() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let checkout = home.join("checkout");
    std::fs::create_dir_all(&checkout)?;
    let own = checkout.join("fleet-command.md");
    std::fs::write(&own, "the checkout's own")?;
    let commands = home.join(".claude/commands");
    std::fs::create_dir_all(&commands)?;
    let path = commands.join("fleet.md");
    std::os::unix::fs::symlink(&own, &path)?;
    assert!(!install_command(home).map_err(anyhow::Error::msg)?);
    assert_eq!(std::fs::read_to_string(&path)?, "the checkout's own");
    std::fs::rename(&checkout, home.join("renamed"))?;
    assert!(install_command(home).map_err(anyhow::Error::msg)?);
    assert_eq!(std::fs::read_to_string(&path)?, COMMAND);
    assert!(!path.symlink_metadata()?.is_symlink());
    Ok(())
}

#[test]
fn the_worker_is_a_skill_any_agent_loads_and_no_longer_an_agent() -> anyhow::Result<()> {
    assert!(generic_agent("fleet-worker").is_none());
    assert!(generic_agent("rust-developer").is_none());
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    assert_eq!(
        install_skills(home).map_err(anyhow::Error::msg)?,
        vec!["fleet-worker".to_string()]
    );
    let skill = std::fs::read_to_string(home.join(".claude/skills/fleet-worker/SKILL.md"))?;
    assert!(skill.contains("name: fleet-worker"));
    assert_eq!(generic_file("worker-contract.md"), Some(skill.as_str()));
    Ok(())
}

#[test]
fn an_agent_file_the_operator_edited_is_never_overwritten() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let home = dir.path();
    let first = install_agents(home).map_err(anyhow::Error::msg)?;
    assert_eq!(first.len(), AGENTS.len());
    assert!(first.iter().any(|name| name == "fleet-capability-author"));
    let path = home.join(".claude/agents/fleet-rule-auditor.md");
    assert_eq!(
        install_agents(home).map_err(anyhow::Error::msg)?,
        Vec::<String>::new()
    );
    std::fs::write(&path, "my own auditor")?;
    assert_eq!(
        install_agents(home).map_err(anyhow::Error::msg)?,
        Vec::<String>::new()
    );
    assert_eq!(std::fs::read_to_string(&path)?, "my own auditor");
    Ok(())
}

#[test]
fn neither_the_leaf_prompts_nor_a_control_seat_role_file_is_written() -> anyhow::Result<()> {
    for control in ["fleet-coordinator", "fleet-acceptance", "fleet-observer"] {
        assert!(generic_agent(control).is_none(), "{control}");
    }
    assert!(generic_file("observer-contract.md").is_none());
    let dir = tempfile::tempdir()?;
    let state = dir.path().join("state");
    install_files(&state).map_err(anyhow::Error::msg)?;
    assert!(state.join("rules.md").is_file());
    assert!(!state.join("leaves").exists());
    Ok(())
}
