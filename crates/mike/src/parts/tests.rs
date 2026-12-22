use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};

use serde_json::json;

use super::{Job, Part, Route, Toggle, all};
use crate::feature_toggles::ToggleApplies;
use crate::settings::{SettingMeta, SettingScope, validate_setting_value};
use crate::state::AppState;
use crate::web_base::route_manifest::{Coverage, route};
use crate::worker_roles::{Need, RoleSpec};
use crate::worker_state::{Cadence, WorkerSpec};

const CENTRAL: &str = "a central list";
const METHODS: [&str; 5] = ["GET", "POST", "PUT", "PATCH", "DELETE"];

fn problems(parts: &[Part<AppState>]) -> Vec<String> {
    let mut found = declared_twice(parts);
    for part in parts {
        let own = undescribed(part)
            .chain(without_a_role(part))
            .chain(unusable_routes(part));
        found.extend(own.map(|problem| format!("part {}: {problem}", part.name)));
    }
    found
}

fn declared_twice(parts: &[Part<AppState>]) -> Vec<String> {
    let central = central_names().into_iter().map(|name| (name, CENTRAL));
    let of_parts = parts
        .iter()
        .flat_map(|part| names_of(part).into_iter().map(|name| (name, part.name)));
    let mut owners: BTreeMap<String, Vec<&str>> = BTreeMap::new();
    for (name, owner) in central.chain(of_parts) {
        owners.entry(name).or_default().push(owner);
    }
    owners
        .into_iter()
        .filter(|(_, by)| by.len() > 1 && by.iter().any(|owner| *owner != CENTRAL))
        .map(|(name, by)| {
            format!(
                "{name} is declared by {}: rename one of them, or delete the one that moved",
                by.join(" and by ")
            )
        })
        .collect()
}

fn names_of(part: &Part<AppState>) -> Vec<String> {
    let records = part.jobs.iter().flat_map(|job| job.records);
    let roles: BTreeSet<&str> = records.clone().filter_map(role_of).collect();
    let settings = part.settings.iter().map(|s| format!("setting {}", s.key));
    let toggles = part.toggles.iter().map(|t| format!("toggle {}", t.key));
    let routes = part.routes.iter();
    settings
        .chain(toggles)
        .chain(roles.into_iter().map(|role| format!("role {role}")))
        .chain(records.map(|record| format!("worker record {}", record.name)))
        .chain(routes.map(|r| format!("route {} {}", r.entry.method, r.entry.path)))
        .chain([format!("part {}", part.name)])
        .collect()
}

fn central_names() -> Vec<String> {
    let features = crate::settings::registry::features().iter();
    let settings = crate::settings::meta::base_entries()
        .into_iter()
        .chain(features.flat_map(|feature| (feature.meta)()));
    let toggles = crate::feature_toggles::meta::BASE_TOGGLES.iter();
    let roles = crate::worker_roles::KNOWN_ROLES.iter();
    let records = crate::serve::worker_specs::WORKERS.iter();
    let routes = crate::api::manifest::group_routes().into_iter();
    settings
        .map(|setting| format!("setting {}", setting.key))
        .chain(toggles.map(|toggle| format!("toggle {}", toggle.key)))
        .chain(roles.map(|role| format!("role {}", role.name)))
        .chain(records.map(|record| format!("worker record {}", record.name)))
        .chain(routes.map(|entry| format!("route {} {}", entry.method, entry.path)))
        .collect()
}

fn undescribed(part: &Part<AppState>) -> impl Iterator<Item = String> {
    let settings = part
        .settings
        .iter()
        .map(|s| (format!("setting {}", s.key), s.label, s.description));
    let toggles = part
        .toggles
        .iter()
        .map(|t| (format!("toggle {}", t.key), t.label, t.description));
    settings
        .chain(toggles)
        .filter(|(_, label, description)| label.is_empty() || description.is_empty())
        .map(|(name, ..)| {
            format!("{name} needs a label and a description: the settings page shows both")
        })
}

fn without_a_role(part: &Part<AppState>) -> impl Iterator<Item = String> {
    part.jobs
        .iter()
        .filter(|job| job.every_machine.is_none() && !job.records.iter().any(has_role))
        .map(|job| {
            let names: Vec<&str> = job.records.iter().map(|record| record.name).collect();
            format!(
                "job [{}] has no role, so every machine would run it: give its record \
                 .role(&ROLE), or say in every_machine why each machine runs it",
                names.join(", ")
            )
        })
}

fn unusable_routes(part: &Part<AppState>) -> impl Iterator<Item = String> {
    part.routes.iter().filter_map(|route| {
        let (method, path) = (route.entry.method, route.entry.path);
        if !METHODS.contains(&method) {
            return Some(format!(
                "route {method} {path} answers nothing: its method must be one of {}",
                METHODS.join(", ")
            ));
        }
        matches!(route.entry.coverage, Coverage::Exempt { reason: "" }).then(|| {
            format!(
                "route {method} {path} is exempt without a reason: say why no MCP tool needs it"
            )
        })
    })
}

fn part_files(folder: &Path) -> Vec<PathBuf> {
    let entries = std::fs::read_dir(folder).into_iter().flatten().flatten();
    entries
        .map(|entry| entry.path())
        .flat_map(|path| {
            if path.is_dir() {
                part_files(&path)
            } else {
                vec![path]
            }
        })
        .filter(|path| path.ends_with("part.rs"))
        .collect()
}

fn unlisted(files: &[PathBuf], parts: &[Part<AppState>]) -> Vec<String> {
    files
        .iter()
        .filter_map(|file| {
            let module = file.parent()?.file_name()?.to_str()?;
            let listed = parts.iter().any(|part| part.name == module);
            (!listed).then(|| {
                format!(
                    "part {module}: {} is not listed, so mike has nothing it declares: add its \
                     part() to all() in crates/mike/src/parts.rs, named after its module",
                    file.display()
                )
            })
        })
        .collect()
}

fn role_of(record: &WorkerSpec) -> Option<&'static str> {
    record.role.map(|role| role.name)
}

fn has_role(record: &WorkerSpec) -> bool {
    record.role.is_some()
}

static SAMPLE_ROLE: RoleSpec = RoleSpec {
    name: "sample_role",
    needs: Need::None,
};

const WITH_ROLE: WorkerSpec =
    WorkerSpec::new("sample", Cadence::Event { backstop: None }).role(&SAMPLE_ROLE);

const WITHOUT_ROLE: WorkerSpec =
    WorkerSpec::new("sample_everywhere", Cadence::Event { backstop: None });

fn setting(key: &'static str, description: &'static str) -> SettingMeta {
    SettingMeta {
        key,
        group: "Sample",
        kind: crate::settings::SettingKind::Bool,
        scope: SettingScope::Global,
        applies: crate::settings::SettingApplies::NextCycle,
        default: json!(false),
        label: "Sample",
        description,
        min_i64: None,
        max_i64: None,
        min_f64: None,
        max_f64: None,
        max_len: None,
        enum_variants: None,
    }
}

fn job(records: &'static [WorkerSpec]) -> Job<AppState> {
    Job::new(records, |_: &AppState| {})
}

fn get_route(method: &'static str, reason: &'static str) -> Route<AppState> {
    let entry = route(method, "/api/sample", Coverage::Exempt { reason });
    Route::new(entry, || async {})
}

#[test]
fn every_registered_part_is_wired_without_a_problem() {
    crate::feature_settings::install();
    let found = problems(&all());

    assert!(found.is_empty(), "\n{}\n", found.join("\n"));
}

#[test]
fn every_part_file_is_listed() {
    let files = part_files(&crate::store::persistence::test_support::crate_dir().join(".."));
    let found = unlisted(&files, &all());

    assert!(!files.is_empty());
    assert!(found.is_empty(), "\n{}\n", found.join("\n"));
}

#[test]
fn part_file_not_listed_names_the_part_and_the_fix() {
    let files = [PathBuf::from("crates/mike-lessons/src/sample/part.rs")];

    assert!(unlisted(&files, &[Part::named("sample")]).is_empty());
    assert_eq!(
        unlisted(&files, &[Part::named("other")]),
        [
            "part sample: crates/mike-lessons/src/sample/part.rs is not listed, so mike has \
             nothing it declares: add its part() to all() in crates/mike/src/parts.rs, named \
             after its module"
        ]
    );
}

#[test]
fn every_registered_part_setting_accepts_its_own_default() {
    crate::feature_settings::install();
    for part in all() {
        for setting in part.settings {
            let outcome = validate_setting_value(setting.key, setting.default);
            assert!(
                outcome.is_ok(),
                "part {}: {outcome:?}: change the default or its range",
                part.name
            );
        }
    }
}

#[test]
fn complete_part_has_no_problem() {
    let part = Part {
        settings: vec![setting("sample.on", "Turns it on.")],
        jobs: vec![job(&[WITH_ROLE])],
        routes: vec![get_route("GET", "the settings page reads it")],
        ..Part::named("sample")
    };

    assert_eq!(problems(&[part]), Vec::<String>::new());
}

#[test]
fn key_declared_twice_names_both_owners_and_the_fix() {
    let first = Part {
        settings: vec![setting("sample.on", "Turns it on.")],
        ..Part::named("first")
    };
    let second = Part {
        settings: vec![
            setting("sample.on", "Turns it on."),
            setting("rerank.enabled", "Turns it on."),
        ],
        ..Part::named("second")
    };

    assert_eq!(
        problems(&[first, second]),
        [
            "setting rerank.enabled is declared by a central list and by second: rename one of \
             them, or delete the one that moved",
            "setting sample.on is declared by first and by second: rename one of them, or delete \
             the one that moved",
        ]
    );
}

#[test]
fn setting_or_toggle_without_a_description_names_the_part_and_the_fix() {
    let part = Part {
        settings: vec![setting("sample.on", "")],
        toggles: vec![Toggle {
            key: "sample_toggle",
            default: false,
            applies: ToggleApplies::Immediate,
            label: "",
            description: "Turns it on.",
        }],
        ..Part::named("sample")
    };

    assert_eq!(
        problems(&[part]),
        [
            "part sample: setting sample.on needs a label and a description: the settings page \
             shows both",
            "part sample: toggle sample_toggle needs a label and a description: the settings page \
             shows both",
        ]
    );
}

#[test]
fn job_without_a_role_names_the_part_until_it_says_why_every_machine_runs_it() {
    let part = |every_machine| Part {
        jobs: vec![Job {
            every_machine,
            ..job(&[WITHOUT_ROLE])
        }],
        ..Part::named("sample")
    };

    assert_eq!(
        problems(&[part(None)]),
        [
            "part sample: job [sample_everywhere] has no role, so every machine would run it: \
             give its record .role(&ROLE), or say in every_machine why each machine runs it"
        ]
    );
    assert!(problems(&[part(Some("reads this machine's own files"))]).is_empty());
}

#[test]
fn route_without_a_reason_or_with_an_unknown_method_names_the_part_and_the_fix() {
    let part = Part {
        routes: vec![get_route("GET", ""), get_route("FETCH", "read by the page")],
        ..Part::named("sample")
    };

    assert_eq!(
        problems(&[part]),
        [
            "part sample: route GET /api/sample is exempt without a reason: say why no MCP tool \
             needs it",
            "part sample: route FETCH /api/sample answers nothing: its method must be one of GET, \
             POST, PUT, PATCH, DELETE",
        ]
    );
}
