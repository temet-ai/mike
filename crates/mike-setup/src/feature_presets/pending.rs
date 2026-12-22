use std::path::Path;

use super::plan::Preset;
use crate::user_config::{ConfigFile, SettingValue, UserConfigError};

pub(crate) const PENDING_KEY: &str = "setup_features";
pub const PENDING_ENV: &str = "MIKE_SETUP_FEATURES";

pub(crate) fn save_pending(config_file: &Path, preset: Preset) -> Result<(), UserConfigError> {
    let mut file = ConfigFile::open(config_file)?;
    file.set(PENDING_KEY, SettingValue::Text(preset.as_str()))?;
    file.save()
}

pub fn clear_pending(config_file: &Path) -> Result<(), UserConfigError> {
    let mut file = ConfigFile::open(config_file)?;
    file.remove(PENDING_KEY);
    file.save()
}

pub fn pending_preset(value: Option<&str>) -> Option<Preset> {
    value.and_then(Preset::parse)
}
