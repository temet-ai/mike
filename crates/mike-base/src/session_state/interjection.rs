use super::origin::{LaunchedFor, Launcher};
use crate::wire::genuine::PromptAuthor;

pub const PROGRAM_LAUNCHERS: [Launcher; 6] = [
    Launcher::TemetHerdr,
    Launcher::TemetWork,
    Launcher::MikeFleet,
    Launcher::AskKit,
    Launcher::MikeJob,
    Launcher::OtherProgram,
];

pub fn is_program(launcher: Option<Launcher>) -> bool {
    launcher.is_some_and(|launcher| PROGRAM_LAUNCHERS.contains(&launcher))
}

pub fn program_codes() -> Vec<String> {
    PROGRAM_LAUNCHERS
        .iter()
        .map(|launcher| launcher.as_str().to_owned())
        .collect()
}

pub fn is_interjection(
    launcher: Option<Launcher>,
    author: PromptAuthor,
    first_prompt: bool,
) -> bool {
    is_program(launcher) && author == PromptAuthor::Person && !first_prompt
}

pub fn stage_key(launcher: Option<Launcher>, launched_for: &LaunchedFor) -> Option<String> {
    let launcher = launcher.filter(|launcher| PROGRAM_LAUNCHERS.contains(launcher))?;
    let part = [&launched_for.role, &launched_for.stage]
        .into_iter()
        .flatten()
        .map(|part| part.trim())
        .find(|part| !part.is_empty())?;
    Some(format!("{}:{part}", launcher.as_str()))
}

#[cfg(test)]
#[path = "interjection_tests.rs"]
mod tests;
