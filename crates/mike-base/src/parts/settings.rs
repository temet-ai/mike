use std::collections::BTreeMap;
use std::ops::RangeInclusive;

use serde_json::Value;

use crate::mike_state::InForce;
use crate::settings::{SettingApplies, SettingKind, SettingMeta, SettingScope};

pub trait PartSettings: Sized {
    const GROUP: &'static str;
    const APPLIES: SettingApplies;

    fn read(from: &mut SettingReader<'_>) -> Self;

    fn declared() -> Vec<SettingMeta> {
        let no_rows = BTreeMap::new();
        let mut reader = SettingReader::over::<Self>(&no_rows);
        Self::read(&mut reader);
        reader.declared
    }

    fn of_rows(rows: &BTreeMap<String, Value>) -> Self {
        Self::read(&mut SettingReader::over::<Self>(rows))
    }

    fn in_force(in_force: &InForce) -> Self {
        Self::of_rows(&in_force.load().rows)
    }
}

pub struct SettingReader<'a> {
    rows: &'a BTreeMap<String, Value>,
    group: &'static str,
    applies: SettingApplies,
    declared: Vec<SettingMeta>,
}

impl<'a> SettingReader<'a> {
    fn over<P: PartSettings>(rows: &'a BTreeMap<String, Value>) -> Self {
        Self {
            rows,
            group: P::GROUP,
            applies: P::APPLIES,
            declared: Vec::new(),
        }
    }

    pub fn text_declared_elsewhere(&self, key: &str) -> Option<String> {
        self.rows.get(key)?.as_str().map(str::to_owned)
    }

    pub fn bool(
        &mut self,
        key: &'static str,
        default: bool,
        label: &'static str,
        description: &'static str,
    ) -> bool {
        let setting = self.setting(key, SettingKind::Bool, default.into(), label, description);
        self.declared.push(setting);
        self.stored(key, Value::as_bool).unwrap_or(default)
    }

    pub fn int<T>(
        &mut self,
        key: &'static str,
        default: T,
        range: RangeInclusive<i64>,
        label: &'static str,
        description: &'static str,
    ) -> T
    where
        T: Copy + Into<Value> + TryFrom<i64>,
    {
        let (min, max) = range.into_inner();
        self.declared.push(SettingMeta {
            min_i64: Some(min),
            max_i64: Some(max),
            ..self.setting(key, SettingKind::Int, default.into(), label, description)
        });
        self.stored(key, Value::as_i64)
            .and_then(|stored| T::try_from(stored.clamp(min, max)).ok())
            .unwrap_or(default)
    }

    pub fn float(
        &mut self,
        key: &'static str,
        default: f64,
        range: RangeInclusive<f64>,
        label: &'static str,
        description: &'static str,
    ) -> f64 {
        let (min, max) = range.into_inner();
        self.declared.push(SettingMeta {
            min_f64: Some(min),
            max_f64: Some(max),
            ..self.setting(key, SettingKind::Float, default.into(), label, description)
        });
        self.stored(key, Value::as_f64)
            .map_or(default, |stored| stored.clamp(min, max))
    }

    pub fn text(
        &mut self,
        key: &'static str,
        default: &'static str,
        max_len: usize,
        label: &'static str,
        description: &'static str,
    ) -> String {
        let setting = self.setting(key, SettingKind::Text, default.into(), label, description);
        self.words(setting, default, max_len)
    }

    pub fn string(
        &mut self,
        key: &'static str,
        default: &'static str,
        max_len: usize,
        label: &'static str,
        description: &'static str,
    ) -> String {
        let setting = self.setting(key, SettingKind::String, default.into(), label, description);
        self.words(setting, default, max_len)
    }

    fn words(&mut self, setting: SettingMeta, default: &str, max_len: usize) -> String {
        let key = setting.key;
        self.declared.push(SettingMeta {
            max_len: Some(max_len),
            ..setting
        });
        self.stored(key, |stored| stored.as_str().map(str::to_owned))
            .filter(|text| !text.trim().is_empty())
            .unwrap_or_else(|| default.to_owned())
    }

    fn setting(
        &self,
        key: &'static str,
        kind: SettingKind,
        default: Value,
        label: &'static str,
        description: &'static str,
    ) -> SettingMeta {
        SettingMeta {
            key,
            group: self.group,
            kind,
            scope: SettingScope::Global,
            applies: self.applies,
            default,
            label,
            description,
            min_i64: None,
            max_i64: None,
            min_f64: None,
            max_f64: None,
            max_len: None,
            enum_variants: None,
        }
    }

    fn stored<T>(&self, key: &str, read: fn(&Value) -> Option<T>) -> Option<T> {
        self.rows.get(key).and_then(read)
    }
}
