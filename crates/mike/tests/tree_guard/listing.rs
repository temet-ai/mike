use std::path::Path;

use anyhow::{Context, Result, ensure};
use serde::Deserialize;

#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Listing {
    #[serde(default)]
    pub(crate) rehome: Vec<Rehome>,
    #[serde(default)]
    pub(crate) host_label: Vec<HostLabel>,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct Rehome {
    pub(crate) file: String,
    pub(crate) function: String,
    pub(crate) owner: String,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct HostLabel {
    pub(crate) file: String,
    pub(crate) function: String,
    pub(crate) reason: String,
}

impl Listing {
    pub(crate) fn load(path: &Path) -> Result<Self> {
        let text =
            std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
        let listing: Self =
            toml::from_str(&text).with_context(|| format!("parse {}", path.display()))?;
        for entry in &listing.rehome {
            ensure!(
                !entry.owner.trim().is_empty(),
                "{}: rehome {} {} has no owner",
                path.display(),
                entry.file,
                entry.function
            );
        }
        for entry in &listing.host_label {
            ensure!(
                !entry.reason.trim().is_empty(),
                "{}: host_label {} {} has no reason",
                path.display(),
                entry.file,
                entry.function
            );
        }
        Ok(listing)
    }
}
