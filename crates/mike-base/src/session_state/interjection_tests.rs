use super::{is_interjection, is_program, program_codes, stage_key};
use crate::session_state::origin::{LaunchedFor, Launcher};
use crate::wire::genuine::PromptAuthor;

const AUTHORS: [PromptAuthor; 4] = [
    PromptAuthor::Person,
    PromptAuthor::Launcher,
    PromptAuthor::Peer,
    PromptAuthor::Harness,
];

fn launched_for(stage: Option<&str>, role: Option<&str>) -> LaunchedFor {
    LaunchedFor {
        issue: Some("temet-ai/mike#697".to_owned()),
        stage: stage.map(str::to_owned),
        role: role.map(str::to_owned),
        ..LaunchedFor::default()
    }
}

#[test]
fn is_interjection_with_a_later_person_prompt_in_a_program_session_is_true() {
    for launcher in [Launcher::TemetWork, Launcher::TemetHerdr] {
        assert!(
            is_interjection(Some(launcher), PromptAuthor::Person, false),
            "{launcher:?}"
        );
    }
}

#[test]
fn is_interjection_with_any_other_author_is_false() {
    for author in AUTHORS {
        assert_eq!(
            is_interjection(Some(Launcher::TemetWork), author, false),
            author == PromptAuthor::Person,
            "{author:?}"
        );
    }
}

#[test]
fn is_interjection_with_the_sessions_first_prompt_is_false() {
    for launcher in Launcher::ALL {
        assert!(
            !is_interjection(Some(launcher), PromptAuthor::Person, true),
            "{launcher:?}"
        );
    }
}

#[test]
fn is_interjection_without_a_program_launcher_is_false() {
    for launcher in [None, Some(Launcher::Person), Some(Launcher::MikeSpawn)] {
        assert!(
            !is_interjection(launcher, PromptAuthor::Person, false),
            "{launcher:?}"
        );
    }
}

#[test]
fn program_launchers_leave_out_only_the_two_a_person_works_in() {
    let people: Vec<Launcher> = Launcher::ALL
        .into_iter()
        .filter(|launcher| !is_program(Some(*launcher)))
        .collect();
    assert_eq!(people, vec![Launcher::Person, Launcher::MikeSpawn]);
    assert_eq!(program_codes().len(), Launcher::ALL.len() - people.len());
}

#[test]
fn stage_key_with_a_role_and_a_stage_prefers_the_role() {
    assert_eq!(
        stage_key(
            Some(Launcher::TemetWork),
            &launched_for(Some("review"), Some("reviewer"))
        )
        .as_deref(),
        Some("temet_work:reviewer")
    );
    assert_eq!(
        stage_key(
            Some(Launcher::TemetHerdr),
            &launched_for(Some("plan-review"), None)
        )
        .as_deref(),
        Some("temet_herdr:plan-review")
    );
}

#[test]
fn stage_key_with_a_blank_role_falls_back_to_the_stage() {
    assert_eq!(
        stage_key(
            Some(Launcher::TemetWork),
            &launched_for(Some("review"), Some("  "))
        )
        .as_deref(),
        Some("temet_work:review")
    );
}

#[test]
fn stage_key_without_a_program_or_a_part_is_none() {
    let reviewer = launched_for(Some("review"), Some("reviewer"));
    assert_eq!(stage_key(Some(Launcher::Person), &reviewer), None);
    assert_eq!(stage_key(Some(Launcher::MikeSpawn), &reviewer), None);
    assert_eq!(stage_key(None, &reviewer), None);
    assert_eq!(
        stage_key(Some(Launcher::TemetWork), &launched_for(None, None)),
        None
    );
}
