use crate::parts::{Part, PartSettings, SettingReader};
use crate::settings::SettingApplies;

pub(crate) fn part<S>() -> Part<S> {
    Part {
        settings: RepeatsSettings::declared(),
        ..Part::named("repeats")
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RepeatsSettings {
    pub calls_per_day: i64,
}

impl PartSettings for RepeatsSettings {
    const GROUP: &'static str = "What you keep saying";
    const APPLIES: SettingApplies = SettingApplies::NextCycle;

    fn read(from: &mut SettingReader<'_>) -> Self {
        Self {
            calls_per_day: from.int(
                "repeats.calls_per_day",
                40,
                0..=500,
                "Calls per day",
                "How many model calls a UTC day all machines together may spend on finding which of your messages ask for the same thing in other words. A call judges five pairs, each pair once; what is left over waits for the next day. 0 asks nothing, and earlier answers still count. It works only while the decisions toggle is on.",
            ),
        }
    }
}
