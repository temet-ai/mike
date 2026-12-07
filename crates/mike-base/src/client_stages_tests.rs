use super::*;

fn session() -> String {
    Uuid::new_v4().to_string()
}

#[test]
fn serves_before_any_declaration_is_false() {
    assert!(!serves(&session(), SELF_IDENTITY));
}

#[test]
fn declare_then_serves_only_the_declared_stages() {
    let id = session();
    declare(&id, &[SELF_IDENTITY, REMINDERS]);
    assert!(serves(&id, SELF_IDENTITY));
    assert!(serves(&id, REMINDERS));
    assert!(!serves(&id, WORKSPACE_BRIEFING));
}

#[test]
fn declare_twice_returns_only_the_newly_added_stages() {
    let id = session();
    assert_eq!(declare(&id, &[SELF_IDENTITY]), vec![SELF_IDENTITY]);
    assert_eq!(
        declare(&id, &[SELF_IDENTITY, GIT_READ_HINT]),
        vec![GIT_READ_HINT]
    );
    assert!(declare(&id, &[SELF_IDENTITY, GIT_READ_HINT]).is_empty());
}

#[test]
fn stage_unknown_names_map_to_nothing() {
    assert_eq!(stage("lessons"), None);
    assert_eq!(stage("nonsense"), None);
}

#[test]
fn declare_for_one_session_does_not_reach_another() {
    let (a, b) = (session(), session());
    declare(&a, &[RECALL]);
    assert!(!serves(&b, RECALL));
}

#[test]
fn restore_rows_make_their_stages_served() {
    let id = Uuid::new_v4();
    let restored = restore(vec![(
        id,
        vec!["self_identity".to_owned(), "workspace_briefing".to_owned()],
    )]);
    assert_eq!(restored, 1);
    assert!(serves(&id.to_string(), SELF_IDENTITY));
    assert!(serves(&id.to_string(), WORKSPACE_BRIEFING));
}

#[test]
fn toggle_key_every_stage_has_a_client_serves_toggle() {
    for stage in STAGES {
        let key = toggle_key(stage);
        assert!(
            key.is_some_and(|k| k.starts_with("client_serves_")),
            "{stage} has no client_serves toggle"
        );
    }
}

#[test]
fn stage_known_name_maps_to_its_constant() {
    for known in STAGES {
        assert_eq!(stage(known), Some(known));
    }
    assert_eq!(stage("mail"), None);
}

#[test]
fn declare_at_the_cap_evicts_only_sessions_not_declared_for_seven_days() {
    let start = Instant::now();
    let old = session();
    declare_at(&old, &[RECALL], start);
    let later = start + KEPT_FOR + Duration::from_secs(1);
    let recent = session();
    declare_at(&recent, &[RECALL], later);
    while DECLARED.len() < MAX_SESSIONS {
        declare_at(&session(), &[RECALL], later);
    }
    let newcomer = session();
    declare_at(&newcomer, &[RECALL], later);
    assert!(!serves(&old, RECALL));
    assert!(serves(&recent, RECALL));
    assert!(serves(&newcomer, RECALL));
}
