use std::ops::Deref;
use std::slice::Iter;

use super::meta::BASE_TOGGLES;
use super::{FeatureToggles, ToggleMeta};
use crate::parts::{Toggle, registered};

pub static TOGGLE_META: ToggleList = ToggleList;

#[derive(Clone, Copy)]
pub struct ToggleList;

impl Deref for ToggleList {
    type Target = [ToggleMeta];

    fn deref(&self) -> &[ToggleMeta] {
        match registered().toggle_list.as_slice() {
            [] => BASE_TOGGLES,
            with_parts => with_parts,
        }
    }
}

impl IntoIterator for ToggleList {
    type Item = &'static ToggleMeta;
    type IntoIter = Iter<'static, ToggleMeta>;

    fn into_iter(self) -> Self::IntoIter {
        TOGGLE_META.iter()
    }
}

pub fn is_on(toggles: &FeatureToggles, key: &str) -> Option<bool> {
    declared(key).map(|toggle| toggle.is_on(toggles))
}

pub fn set(toggles: &mut FeatureToggles, key: &str, enabled: bool) -> Option<()> {
    let toggle = declared(key)?;
    toggles.of_parts.insert(toggle.key.to_owned(), enabled);
    Some(())
}

fn declared(key: &str) -> Option<&'static Toggle> {
    registered().toggles.iter().find(|toggle| toggle.key == key)
}
