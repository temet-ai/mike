use super::spawn_local_answers;
use super::worker::WORKER;
use crate::parts::{FromRef, Job, Part, PartSettings, SettingReader};
use crate::settings::SettingApplies;
use crate::state::AppState;

const NAME_CHARS: usize = 200;

pub fn part<S>() -> Part<S>
where
    S: Clone + Send + Sync + 'static,
    AppState: FromRef<S>,
{
    Part {
        settings: LocalAnswerSettings::declared(),
        jobs: vec![Job::new(&[WORKER], spawn_local_answers)],
        ..Part::named("local_answers")
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAnswerSettings {
    pub machine: String,
    pub url: String,
    pub model: String,
}

impl PartSettings for LocalAnswerSettings {
    const GROUP: &'static str = "Decisions";
    const APPLIES: SettingApplies = SettingApplies::NextCycle;

    fn read(from: &mut SettingReader<'_>) -> Self {
        Self {
            machine: from.string(
                "local_answers.machine",
                "",
                NAME_CHARS,
                "Machine of the local model",
                "The name of the machine whose local model answers, beside Jev, whether a turn was corrected. The answers are only compared with Jev's. Empty turns it off.",
            ),
            url: from.string(
                "local_answers.url",
                "http://127.0.0.1:11437",
                NAME_CHARS,
                "Address of the local model",
                "Where the model's server listens on that machine. It must be a loopback address, because the text of the turn is sent to it. Any other address is refused.",
            ),
            model: from.string(
                "local_answers.model",
                "qwen3-4b-turn-judge-1",
                NAME_CHARS,
                "Name of the local model",
                "The name its server gives the model, stored with each answer. While the server gives another name, no answer is stored. A new name has the turns of the last day answered again.",
            ),
        }
    }
}
