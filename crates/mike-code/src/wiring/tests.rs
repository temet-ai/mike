use anyhow::{Context, Result};

use super::{Kind, WiringFinding, WiringRules, check, counts, introduced};
use crate::SourceFile;

const RULES: &str = include_str!("../../../../.mike/structural/wiring.yml");

fn rules() -> Result<WiringRules> {
    WiringRules::from_yaml(RULES).context("the repo's wiring rules do not load")
}

fn file(path: &str, content: &str) -> SourceFile {
    SourceFile {
        path: path.to_owned(),
        content: content.to_owned(),
    }
}

fn names(findings: &[WiringFinding], kind: Kind) -> Vec<&str> {
    findings
        .iter()
        .filter(|finding| finding.kind == kind)
        .map(|finding| finding.name.as_str())
        .collect()
}

fn run(files: &[SourceFile]) -> Result<Vec<WiringFinding>> {
    Ok(check(&rules()?, files))
}

#[test]
fn the_repo_rules_load_with_one_rule_per_kind() -> Result<()> {
    let rules = rules()?;
    assert_eq!(rules.ids().len(), Kind::ALL.len(), "{:?}", rules.ids());
    Ok(())
}

#[test]
fn a_pub_fn_nothing_calls_is_a_finding() -> Result<()> {
    let found = run(&[file(
        "crates/demo/src/lib.rs",
        "pub fn orphan() {}\npub(crate) fn hidden() {}\nfn main() {}\n",
    )])?;
    assert_eq!(names(&found, Kind::PubFnNoCaller), vec!["orphan"]);
    Ok(())
}

#[test]
fn a_pub_fn_with_a_production_caller_is_not_a_finding() -> Result<()> {
    let found = run(&[
        file("crates/demo/src/lib.rs", "pub fn adopted() {}\n"),
        file(
            "crates/demo/src/main.rs",
            "fn main() { demo::adopted(); }\n",
        ),
    ])?;
    assert!(names(&found, Kind::PubFnNoCaller).is_empty(), "{found:?}");
    Ok(())
}

#[test]
fn a_caller_inside_a_test_module_does_not_count() -> Result<()> {
    let found = run(&[file(
        "crates/demo/src/lib.rs",
        "pub fn only_tested() {}\n#[cfg(test)]\nmod tests {\n    #[test]\n    fn t() { super::only_tested(); }\n}\n",
    )])?;
    assert_eq!(names(&found, Kind::PubFnNoCaller), vec!["only_tested"]);
    Ok(())
}

#[test]
fn a_caller_in_a_test_file_does_not_count() -> Result<()> {
    let found = run(&[
        file("crates/demo/src/lib.rs", "pub fn only_tested() {}\n"),
        file(
            "crates/demo/src/lib_tests.rs",
            "fn t() { crate::only_tested(); }\n",
        ),
    ])?;
    assert_eq!(names(&found, Kind::PubFnNoCaller), vec!["only_tested"]);
    Ok(())
}

#[test]
fn recursion_and_a_use_declaration_are_not_callers() -> Result<()> {
    let found = run(&[
        file(
            "crates/demo/src/lib.rs",
            "pub fn loops(n: u32) { if n > 0 { loops(n - 1) } }\n",
        ),
        file("crates/demo/src/other.rs", "use crate::loops;\n"),
    ])?;
    assert_eq!(names(&found, Kind::PubFnNoCaller), vec!["loops"]);
    Ok(())
}

#[test]
fn a_method_call_and_a_call_inside_a_macro_are_callers() -> Result<()> {
    let found = run(&[file(
        "crates/demo/src/lib.rs",
        "impl A { pub fn go(&self) {} pub fn later(&self) {} }\nfn run(a: A) { a.go(); vec![a.later()]; }\n",
    )])?;
    assert!(names(&found, Kind::PubFnNoCaller).is_empty(), "{found:?}");
    Ok(())
}

#[test]
fn a_function_named_in_a_serde_attribute_has_a_caller() -> Result<()> {
    let found = run(&[file(
        "crates/demo/src/dto.rs",
        "pub fn read_loose() {}\npub fn fallback() {}\npub fn lost() {}\n#[derive(Deserialize)]\nstruct Dto {\n    #[serde(default = \"fallback\")]\n    a: u8,\n    #[serde(\n        default,\n        deserialize_with = \"crate::dto::read_loose\"\n    )]\n    b: u8,\n}\n",
    )])?;
    assert_eq!(names(&found, Kind::PubFnNoCaller), vec!["lost"]);
    Ok(())
}

#[test]
fn a_request_stage_nothing_constructs_is_a_finding() -> Result<()> {
    let stage = "pub struct Lost;\nimpl RequestStage for Lost {}\npub struct Wired;\nimpl RequestStage for Wired {}\n";
    let registry =
        "fn registry() -> Vec<Box<dyn RequestStage>> { vec![Box::new(crate::a::Wired)] }\n";
    let found = run(&[
        file("crates/demo/src/stage.rs", stage),
        file("crates/demo/src/pipeline.rs", registry),
    ])?;
    assert_eq!(names(&found, Kind::StageUnregistered), vec!["Lost"]);
    Ok(())
}

#[test]
fn a_spawn_fn_nothing_calls_is_a_worker_finding_and_not_a_pub_fn_finding() -> Result<()> {
    let found = run(&[
        file(
            "crates/demo/src/worker.rs",
            "pub fn spawn_lost(s: &S) {}\npub fn spawn_started(s: &S) {}\n",
        ),
        file(
            "crates/demo/src/workers.rs",
            "fn start(s: &S) { crate::worker::spawn_started(s); }\n",
        ),
    ])?;
    assert_eq!(names(&found, Kind::WorkerUnspawned), vec!["spawn_lost"]);
    assert!(names(&found, Kind::PubFnNoCaller).is_empty(), "{found:?}");
    Ok(())
}

const META: &str = "pub const READ_KEY: &str = \"demo.read\";\nfn entries() -> Vec<SettingMeta> {\n    vec![\n        SettingMeta { key: \"demo.unread\", group: \"g\" },\n        SettingMeta { key: READ_KEY, group: \"g\" },\n        SettingMeta { key: \"demo.in_spa\", group: \"g\" },\n    ]\n}\n";

#[test]
fn a_setting_nothing_reads_is_a_finding_and_each_read_form_counts() -> Result<()> {
    let found = run(&[
        file("crates/mike-base/src/settings/meta_demo.rs", META),
        file(
            "crates/demo/src/worker.rs",
            "fn tick(s: &S) { s.get(READ_KEY); }\n",
        ),
        file(
            "frontend/src/lib/panel.ts",
            "export const k = 'demo.in_spa';\n",
        ),
    ])?;
    assert_eq!(names(&found, Kind::SettingUnread), vec!["demo.unread"]);
    Ok(())
}

const MANIFEST: &str = "pub(super) const ROUTES: &[RouteEntry] = &[\n    route(\"GET\", \"/api/lost\", C),\n    route(\"GET\", \"/api/things/{id}\", C),\n    route(\"GET\", \"/api/prefixed/{id}/deep\", C),\n];\nfn register(r: Router) -> Router { r.route(\"/api/lost\", get(h)) }\n";

#[test]
fn a_route_nothing_calls_is_a_finding_and_template_and_prefix_calls_count() -> Result<()> {
    let found = run(&[
        file("crates/demo/src/api/manifest/things.rs", MANIFEST),
        file(
            "frontend/src/lib/api.ts",
            "const a = `/api/things/${encodeURIComponent(id)}`;\nconst b = `/api/prefixed/${id}/deep`;\n// GET /api/lost\n",
        ),
    ])?;
    assert_eq!(names(&found, Kind::RouteUnconsumed), vec!["/api/lost"]);
    Ok(())
}

const PIECES_MANIFEST: &str = "pub(super) const ROUTES: &[RouteEntry] = &[\n    route(\"GET\", \"/api/kinds\", C),\n    route(\"GET\", \"/api/kinds/tables\", C),\n    route(\"PATCH\", \"/api/kinds/{kind}\", C),\n    route(\"POST\", \"/api/kinds/{kind}/stop\", C),\n    route(\"POST\", \"/api/links/{id}/confirm\", C),\n    route(\"POST\", \"/api/signals/v1/{signal}\", C),\n];\n";

fn unconsumed(files: &[(&str, &str)]) -> Result<Vec<String>> {
    let mut all = vec![file(
        "crates/demo/src/api/manifest/kinds.rs",
        PIECES_MANIFEST,
    )];
    all.extend(files.iter().map(|(path, content)| file(path, content)));
    let found = run(&all)?;
    Ok(names(&found, Kind::RouteUnconsumed)
        .into_iter()
        .map(str::to_owned)
        .collect())
}

#[test]
fn a_route_path_built_on_a_constant_is_a_call_and_its_siblings_stay_findings() -> Result<()> {
    let left = unconsumed(&[(
        "frontend/src/lib/api/kinds.ts",
        "const BASE = '/api/kinds';\nconst a = `${BASE}/${encodeURIComponent(kind)}`;\n",
    )])?;
    assert_eq!(
        left,
        vec![
            "/api/kinds/tables",
            "/api/kinds/{}/stop",
            "/api/links/{}/confirm",
            "/api/signals/v1/{}"
        ]
    );
    Ok(())
}

#[test]
fn a_constant_built_on_another_constant_is_followed() -> Result<()> {
    let left = unconsumed(&[(
        "frontend/src/lib/api/kinds.ts",
        "const ROOT = '/api/kinds';\nconst TABLES = `${ROOT}/tables`;\nconst a = `${TABLES}?limit=5`;\nconst b = `${ROOT}/${kind}/stop`;\n",
    )])?;
    assert_eq!(
        left,
        vec![
            "/api/kinds/{}",
            "/api/links/{}/confirm",
            "/api/signals/v1/{}"
        ]
    );
    Ok(())
}

#[test]
fn a_constant_with_two_values_in_one_file_is_not_followed() -> Result<()> {
    let left = unconsumed(&[(
        "frontend/src/lib/api/kinds.ts",
        "function a() {\n\tconst path = '/api/kinds';\n\treturn path;\n}\nfunction b() {\n\tconst path = '/api/other';\n\treturn `${path}/tables`;\n}\n",
    )])?;
    assert!(left.contains(&"/api/kinds/tables".to_owned()), "{left:?}");
    Ok(())
}

#[test]
fn a_constant_whose_name_is_bound_again_in_the_file_is_not_followed() -> Result<()> {
    for rebound in [
        "const tables = (path: string) => `${path}/tables`;\n",
        "function tables(path: string, limit: number): string {\n\treturn `${path}/tables`;\n}\n",
        "let path = pick();\nconst a = `${path}/tables`;\n",
    ] {
        let source = format!("const path = '/api/kinds';\n{rebound}");
        let left = unconsumed(&[("frontend/src/lib/api/kinds.ts", &source)])?;
        assert!(
            left.contains(&"/api/kinds/tables".to_owned()),
            "{rebound}: {left:?}"
        );
    }
    Ok(())
}

#[test]
fn a_commented_out_constant_is_not_followed() -> Result<()> {
    let left = unconsumed(&[(
        "frontend/src/lib/api/kinds.ts",
        "// const BASE = '/api/kinds';\nconst a = `${BASE}/tables`;\n",
    )])?;
    assert!(left.contains(&"/api/kinds/tables".to_owned()), "{left:?}");
    Ok(())
}

#[test]
fn a_path_inside_an_inline_test_module_is_not_a_call() -> Result<()> {
    let left = unconsumed(&[(
        "crates/demo/src/client.rs",
        "pub const TABLES: &str = \"/api/kinds/tables\";\n#[cfg(test)]\nmod tests {\n    const STOP: &str = \"/api/kinds/k1/stop\";\n}\n",
    )])?;
    assert!(!left.contains(&"/api/kinds/tables".to_owned()), "{left:?}");
    assert!(left.contains(&"/api/kinds/{}/stop".to_owned()), "{left:?}");
    Ok(())
}

#[test]
fn a_path_prefix_in_the_user_guide_is_not_a_call() -> Result<()> {
    let left = unconsumed(&[(
        "docs/user-guide/kinds.md",
        "Routes under `/api/kinds/` and `/api/links/{id}/` answer JSON.\n",
    )])?;
    assert!(left.contains(&"/api/kinds/tables".to_owned()), "{left:?}");
    assert!(
        left.contains(&"/api/links/{}/confirm".to_owned()),
        "{left:?}"
    );
    Ok(())
}

#[test]
fn a_placeholder_for_a_fixed_segment_is_a_call_when_no_route_has_that_exact_path() -> Result<()> {
    let left = unconsumed(&[(
        "frontend/src/lib/api/links.ts",
        "const a = `/api/links/${id}/${action}`;\nconst b = `/api/kinds/${kind}`;\n",
    )])?;
    assert_eq!(
        left,
        vec![
            "/api/kinds",
            "/api/kinds/tables",
            "/api/kinds/{}/stop",
            "/api/signals/v1/{}"
        ]
    );
    Ok(())
}

#[test]
fn a_fixed_segment_for_a_placeholder_is_a_call() -> Result<()> {
    let left = unconsumed(&[(
        "scripts/hooks/install",
        "url = base + \"/api/signals/v1/logs\"\n",
    )])?;
    assert!(!left.contains(&"/api/signals/v1/{}".to_owned()), "{left:?}");
    assert!(left.contains(&"/api/kinds".to_owned()), "{left:?}");
    Ok(())
}

#[test]
fn a_route_an_agent_or_the_user_guide_asks_for_is_called_and_a_design_doc_does_not_count()
-> Result<()> {
    let left = unconsumed(&[
        (
            ".claude/agents/observer.md",
            "Run `curl $MIKE/api/kinds`.\n",
        ),
        ("docs/user-guide/kinds.md", "Ask `GET /api/kinds/tables`.\n"),
        ("docs/ARCHITECTURE.md", "| `/api/links/{id}/confirm` |\n"),
    ])?;
    assert_eq!(
        left,
        vec![
            "/api/kinds/{}",
            "/api/kinds/{}/stop",
            "/api/links/{}/confirm",
            "/api/signals/v1/{}"
        ]
    );
    Ok(())
}

#[test]
fn a_setup_client_path_below_its_api_base_is_a_call() -> Result<()> {
    let left = unconsumed(&[(
        "crates/mike-setup/src/tui/client/kinds.rs",
        "fn a(b: &str) -> String {\n    format!(\"{}/kinds/tables\", b)\n}\n",
    )])?;
    assert!(!left.contains(&"/api/kinds/tables".to_owned()), "{left:?}");
    assert!(left.contains(&"/api/kinds".to_owned()), "{left:?}");
    Ok(())
}

#[test]
fn a_setting_read_by_its_last_part_in_the_assistant_service_is_read() -> Result<()> {
    let meta = "fn entries() -> Vec<SettingMeta> {\n    vec![\n        SettingMeta { key: \"prompt_assistant.effort\", group: \"g\" },\n        SettingMeta { key: \"prompt_assistant.unread\", group: \"g\" },\n    ]\n}\n";
    let found = run(&[
        file("crates/mike-base/src/settings/meta_assistants.rs", meta),
        file(
            "services/prompt-assistant/src/settings.ts",
            "const KEY_PREFIX = 'prompt_assistant.';\nconst get = (suffix: string) => byKey.get(`${KEY_PREFIX}${suffix}`);\nconst effort = asEffort(get('effort'), D.effort);\n",
        ),
    ])?;
    assert_eq!(
        names(&found, Kind::SettingUnread),
        vec!["prompt_assistant.unread"]
    );
    Ok(())
}

#[test]
fn introduced_reports_only_findings_the_later_tree_adds() -> Result<()> {
    let base = run(&[file("crates/demo/src/lib.rs", "pub fn old() {}\n")])?;
    let head = run(&[file(
        "crates/demo/src/lib.rs",
        "pub fn old() {}\npub fn fresh() {}\n",
    )])?;
    let added = introduced(&base, &head);
    assert_eq!(names(&added, Kind::PubFnNoCaller), vec!["fresh"]);
    assert!(introduced(&head, &head).is_empty());
    Ok(())
}

#[test]
fn counts_names_every_kind_even_when_zero() -> Result<()> {
    let found = run(&[file("crates/demo/src/lib.rs", "pub fn orphan() {}\n")])?;
    let counted = counts(&found);
    assert_eq!(counted.len(), Kind::ALL.len());
    assert_eq!(counted.get(&Kind::PubFnNoCaller), Some(&1));
    assert_eq!(counted.get(&Kind::RouteUnconsumed), Some(&0));
    Ok(())
}

#[test]
fn a_rule_that_does_not_parse_names_the_rule() -> Result<()> {
    let broken = "rules:\n  - id: bad\n    kind: pub_fn_no_caller\n    message: m\n    declare:\n      ast: { language: rust, rule: { kind: function_item } }\n    uses:\n      - scope: [crates/]\n";
    let err = WiringRules::from_yaml(broken)
        .err()
        .context("a use with neither ast nor text must be refused")?;
    assert!(err.to_string().contains("bad"), "{err}");
    Ok(())
}
