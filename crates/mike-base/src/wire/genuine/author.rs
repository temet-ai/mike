use super::PromptKind;
use crate::extract::request::entrypoint::{entrypoint_from_user_agent, is_scheduled_run};
use crate::session_state::Launcher;
use crate::session_state::kind::Entrypoint;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PromptAuthor {
    Person,
    Launcher,
    Peer,
    Harness,
}

impl PromptKind {
    pub fn author(self) -> PromptAuthor {
        match self {
            PromptKind::Genuine => PromptAuthor::Person,
            PromptKind::LauncherPrompt => PromptAuthor::Launcher,
            PromptKind::PeerMessage | PromptKind::MailboxDelivery => PromptAuthor::Peer,
            _ => PromptAuthor::Harness,
        }
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpeningLaunch {
    pub launcher: Option<String>,
    pub has_brief: bool,
}

impl OpeningLaunch {
    fn gave_the_prompt(&self) -> bool {
        match self.launcher.as_deref().and_then(Launcher::parse) {
            None | Some(Launcher::Person) => false,
            Some(Launcher::MikeSpawn) => self.has_brief,
            Some(_) => true,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct SessionPromptFacts {
    pub run_by_a_program: bool,
    pub scheduled: bool,
    pub launched_first: bool,
}

impl SessionPromptFacts {
    pub fn of(user_agent: Option<&str>, opening: Option<&OpeningLaunch>) -> Self {
        let entrypoint = user_agent.and_then(entrypoint_from_user_agent);
        Self {
            run_by_a_program: entrypoint
                .as_deref()
                .and_then(Entrypoint::of)
                .is_some_and(Entrypoint::is_a_programs),
            scheduled: user_agent.is_some_and(is_scheduled_run),
            launched_first: opening.is_some_and(OpeningLaunch::gave_the_prompt),
        }
    }

    #[must_use]
    pub fn driven(self, by_a_program: bool) -> Self {
        Self {
            run_by_a_program: self.run_by_a_program || by_a_program,
            ..self
        }
    }

    pub(super) fn say_launcher(self) -> bool {
        self.run_by_a_program || self.launched_first
    }
}
