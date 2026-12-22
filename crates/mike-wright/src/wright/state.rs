use std::ops::Deref;
use std::sync::Arc;

use super::remedies::{RuleOwner, SettingOwner};
use crate::base_state::BaseState;

#[derive(Clone)]
pub struct WrightState {
    pub base: BaseState,
    pub settings: Option<Arc<dyn SettingOwner>>,
    pub rules: Option<Arc<dyn RuleOwner>>,
}

impl Deref for WrightState {
    type Target = BaseState;

    fn deref(&self) -> &BaseState {
        &self.base
    }
}
