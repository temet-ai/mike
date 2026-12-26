use serde_json::json;

use super::{Job, Part, PartSettings, SettingReader, Toggle, register};
use crate::base_state::BaseState;
use crate::feature_toggles::{
    FeatureToggles, TOGGLE_META, ToggleApplies, get_toggle_enabled, set_toggle_enabled,
};
use crate::mike_state::InForce;
use crate::settings::{SETTINGS_META, SettingApplies, SettingKind, validate_setting_value};
use crate::worker_roles::{self, Need, RoleSpec};
use crate::worker_state::{Cadence, WorkerSpec};

#[derive(Debug, PartialEq)]
struct Sample {
    on: bool,
    days: i64,
    share: f64,
    prompt: String,
    place: String,
}

impl PartSettings for Sample {
    const GROUP: &'static str = "Sample";
    const APPLIES: SettingApplies = SettingApplies::NextCycle;

    fn read(from: &mut SettingReader<'_>) -> Self {
        Self {
            on: from.bool("sample.on", false, "On", "Turns it on."),
            days: from.int("sample.days", 14, 1..=90, "Days", "How far back."),
            share: from.float("sample.share", 0.5, 0.0..=1.0, "Share", "How much."),
            prompt: from.text("sample.prompt", "Ask.", 100, "Prompt", "What it asks."),
            place: from.string("sample.place", "", 100, "Place", "Where it runs."),
        }
    }
}

const SAMPLE_TOGGLE: Toggle = Toggle {
    key: "sample_toggle",
    default: true,
    applies: ToggleApplies::Immediate,
    label: "Sample",
    description: "A toggle a part declares.",
};

static SAMPLE_ROLE: RoleSpec = RoleSpec {
    name: "sample_role",
    needs: Need::None,
};

const SAMPLE_RECORD: WorkerSpec =
    WorkerSpec::new("sample", Cadence::Event { backstop: None }).role(&SAMPLE_ROLE);

fn sample() -> Part<BaseState> {
    Part {
        settings: Sample::declared(),
        toggles: vec![SAMPLE_TOGGLE],
        jobs: vec![Job::new(&[SAMPLE_RECORD], |_: &BaseState| {})],
        ..Part::named("sample")
    }
}

fn read(rows: &[(&str, serde_json::Value)]) -> Sample {
    let in_force = InForce::default();
    for (key, value) in rows {
        in_force.set_shared_for_tests(key, value.clone());
    }
    Sample::in_force(&in_force)
}

#[test]
fn settings_without_rows_read_their_declared_defaults() {
    assert_eq!(
        read(&[]),
        Sample {
            on: false,
            days: 14,
            share: 0.5,
            prompt: "Ask.".to_owned(),
            place: String::new(),
        }
    );
}

#[test]
fn int_stored_out_of_range_reads_as_the_nearest_allowed_value() {
    assert_eq!(read(&[("sample.days", json!(400))]).days, 90);
    assert_eq!(read(&[("sample.days", json!(-3))]).days, 1);
}

#[test]
fn float_stored_out_of_range_reads_as_the_nearest_allowed_value() {
    let with_share = |share| Sample { share, ..read(&[]) };

    assert_eq!(read(&[("sample.share", json!(1.5))]), with_share(1.0));
    assert_eq!(read(&[("sample.share", json!(-2))]), with_share(0.0));
}

#[test]
fn settings_stored_with_the_wrong_type_or_blank_read_their_default() {
    assert_eq!(read(&[("sample.days", json!("ten"))]).days, 14);
    assert!(!read(&[("sample.on", json!("yes"))]).on);
    assert_eq!(read(&[("sample.prompt", json!(" \n "))]).prompt, "Ask.");
    assert_eq!(read(&[("sample.place", json!("omit"))]).place, "omit");
}

#[test]
fn settings_declared_carry_what_the_settings_page_shows() {
    let declared = Sample::declared();
    let found: Vec<_> = declared
        .iter()
        .map(|s| {
            (
                s.key,
                s.group,
                s.kind,
                s.default.clone(),
                s.label,
                s.min_i64,
            )
        })
        .collect();

    assert_eq!(
        found,
        [
            (
                "sample.on",
                "Sample",
                SettingKind::Bool,
                json!(false),
                "On",
                None
            ),
            (
                "sample.days",
                "Sample",
                SettingKind::Int,
                json!(14),
                "Days",
                Some(1)
            ),
            (
                "sample.share",
                "Sample",
                SettingKind::Float,
                json!(0.5),
                "Share",
                None
            ),
            (
                "sample.prompt",
                "Sample",
                SettingKind::Text,
                json!("Ask."),
                "Prompt",
                None
            ),
            (
                "sample.place",
                "Sample",
                SettingKind::String,
                json!(""),
                "Place",
                None
            ),
        ]
    );
}

#[test]
fn registered_settings_join_the_settings_list_and_its_validation() {
    let before = SETTINGS_META.len();
    register(vec![sample()]);

    assert_eq!(SETTINGS_META.len(), before + 5);
    assert!(validate_setting_value("sample.days", json!(90)).is_ok());
    assert!(validate_setting_value("sample.days", json!(91)).is_err());
    assert!(validate_setting_value("sample.place", json!("")).is_ok());
}

#[test]
fn registered_toggle_is_listed_and_can_be_read_and_switched() -> anyhow::Result<()> {
    let toggles = FeatureToggles::default();
    assert_eq!(get_toggle_enabled(&toggles, "sample_toggle"), None);
    let before = TOGGLE_META.len();
    register(vec![sample()]);

    assert_eq!(TOGGLE_META.len(), before + 1);
    assert_eq!(get_toggle_enabled(&toggles, "sample_toggle"), Some(true));
    let off = set_toggle_enabled(&toggles, "sample_toggle", false)
        .ok_or_else(|| anyhow::anyhow!("the toggle must be known"))?;
    assert_eq!(get_toggle_enabled(&off, "sample_toggle"), Some(false));
    assert!(!SAMPLE_TOGGLE.is_on(&off));
    assert!(set_toggle_enabled(&toggles, "not_a_toggle", true).is_none());
    Ok(())
}

#[test]
fn registered_job_role_is_known_to_the_lease_and_machine_lists() {
    register(vec![sample()]);

    assert_eq!(worker_roles::spec("sample_role"), Some(&SAMPLE_ROLE));
    assert!(worker_roles::names().contains(&"sample_role"));
}
