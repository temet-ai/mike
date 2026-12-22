use std::collections::HashSet;

use super::*;

fn names(profile: Profile) -> HashSet<String> {
    tools_for(profile)
        .iter()
        .map(|t| t.name.as_ref().to_string())
        .collect()
}

#[test]
fn profile_names_parse_whichever_the_case() {
    for (text, profile) in [
        ("core", Profile::Core),
        ("lean", Profile::Core),
        (" CORE ", Profile::Core),
        ("Full", Profile::Full),
        ("all", Profile::Full),
    ] {
        assert_eq!(Profile::parse(text), Some(profile), "{text}");
    }
    assert_eq!(Profile::parse("seat"), None);
    assert_eq!(Profile::parse(""), None);
}

#[test]
fn the_default_profile_is_core() {
    assert_eq!(Profile::default(), Profile::Core);
}

#[test]
fn core_serves_exactly_the_tools_it_lists_each_once() {
    let listed = core_names();
    let unique: HashSet<String> = listed.iter().map(|name| name.to_string()).collect();
    assert_eq!(unique.len(), listed.len(), "core lists a name twice");
    assert_eq!(names(Profile::Core), unique);
}

#[test]
fn full_serves_every_tool() {
    assert_eq!(tools_for(Profile::Full).len(), all_tools().len());
}

#[test]
fn only_full_serves_the_roster_and_receipt_upkeep_tools() {
    assert_eq!(FULL_ONLY_TOOLS.len(), 4);
    let (core, full) = (names(Profile::Core), names(Profile::Full));
    for tool in FULL_ONLY_TOOLS {
        assert!(full.contains(*tool), "full lacks {tool}");
        assert!(
            !core.contains(*tool),
            "core serves {tool}, which only full may"
        );
    }
}

#[test]
fn every_tool_is_in_core_or_named_as_full_only() {
    let placed: HashSet<&str> = core_names()
        .into_iter()
        .chain(FULL_ONLY_TOOLS.iter().copied())
        .chain(ONLY_IN_FULL.iter().copied())
        .collect();
    let missing: Vec<String> = all_tools()
        .iter()
        .map(|t| t.name.as_ref().to_string())
        .filter(|n| !placed.contains(n.as_str()))
        .collect();
    assert!(
        missing.is_empty(),
        "tools in no profile: {missing:?}. Add each to CORE_TOOL_NAMES or to ONLY_IN_FULL"
    );
}
