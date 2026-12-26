use crate::parts::{PartSettings, SettingReader};
use crate::settings::SettingApplies;
use crate::settings::meta_decisions::{BUILT_IN_CORRECTIONS, LOCAL_CORRECTIONS_KEY};

const NAME_CHARS: usize = 200;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalAnswerSettings {
    pub machine: String,
    pub url: String,
    pub model: String,
    pub decides: bool,
    pub corrections: String,
}

impl LocalAnswerSettings {
    pub fn decides_corrections(&self) -> bool {
        self.decides && !self.machine.trim().is_empty()
    }
}

impl PartSettings for LocalAnswerSettings {
    const GROUP: &'static str = "Decisions";
    const APPLIES: SettingApplies = SettingApplies::NextCycle;

    fn read(from: &mut SettingReader<'_>) -> Self {
        Self {
            corrections: from
                .text_declared_elsewhere(LOCAL_CORRECTIONS_KEY)
                .unwrap_or_else(|| BUILT_IN_CORRECTIONS.to_owned()),
            machine: from.string(
                "local_answers.machine",
                "",
                NAME_CHARS,
                "Machine of the local model",
                "The name of the machine whose worker has the local model answer whether a turn was corrected. Its answers are compared with the turn judge's, and local_answers.decides says which of the two counts. Empty stops this check; the decision points still use the model.",
            ),
            url: from.string(
                "local_answers.url",
                "http://127.0.0.1:11437",
                NAME_CHARS,
                "Address of the local model",
                "Where the model's server listens. This model answers every decision point. Every machine sends the text its questions need there, so a machine that is not the model's own needs an address it can reach. Any address but a loopback one needs semantic.allow_remote_embedding.",
            ),
            model: from.string(
                "local_answers.model",
                "qwen3-4b-decisions-2",
                NAME_CHARS,
                "Name of the local model",
                "The name its server gives the model, stored with each answer. While the server gives another name, its answers do not count. A new name has the turns of the last day answered again.",
            ),
            decides: from.bool(
                "local_answers.decides",
                false,
                "Local model decides corrections",
                "On, the local model decides whether a turn was corrected. When it gives no answer within ten seconds, the turn judge's own answer counts. Off, the turn judge's own answers decide it. The judge's other answers settle the rest of the verdict either way.",
            ),
        }
    }
}
