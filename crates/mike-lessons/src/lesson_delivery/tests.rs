use super::select::PromptLessons;
use super::*;
use crate::lesson_worker::{LessonRoute, LessonSnapshot};

fn select_for_prompt(request: PromptLessons<'_>) -> Vec<DeliveredLesson> {
    select_counted(request).lessons
}

#[test]
fn held_ids_are_read_from_tagged_text_in_a_json_body() {
    let body = br#"{"messages":[{"role":"user","content":[{"type":"text","text":"<system-reminder>\n[lesson:12] [correction] a\n[lesson:7] [convention] b\n[lesson:12] again\n</system-reminder>"}]}]}"#;
    assert_eq!(held_lesson_ids(body), vec![12, 7]);
}

#[test]
fn malformed_tags_are_ignored() {
    assert!(held_lesson_ids(b"[lesson:] [lesson:x] [lesson:5 no close [lesson:").is_empty());
    assert!(held_lesson_ids(b"").is_empty());
}

#[test]
fn held_tags_carry_the_revision_when_the_tag_has_one() {
    let body = b"[lesson:12 rev:3] a [lesson:7] b [lesson:12 rev:3] again [lesson:12 rev:4] c";
    assert_eq!(
        held_lesson_tags(body),
        vec![
            HeldTag {
                id: 12,
                revision: Some(3)
            },
            HeldTag {
                id: 7,
                revision: None
            },
            HeldTag {
                id: 12,
                revision: Some(4)
            },
        ]
    );
    assert_eq!(held_lesson_ids(body), vec![12, 7]);
}

#[test]
fn malformed_revisions_are_ignored() {
    assert!(
        held_lesson_tags(b"[lesson:5 rev:] [lesson:5 rev:x] [lesson:5 rev:2 [lesson:5 rev]")
            .is_empty()
    );
}

#[tokio::test]
async fn client_holds_lessons_only_for_a_session_that_declared_lessons() -> anyhow::Result<()> {
    let state =
        crate::state::AppState::new(crate::config::ProxyConfig::for_tests_in_memory()).await?;
    let (asked, other) = (
        uuid::Uuid::new_v4().to_string(),
        uuid::Uuid::new_v4().to_string(),
    );
    let mut toggles = (*state.in_force.toggles()).clone();
    toggles.mod_lesson_delivery = true;
    state.in_force.set_toggles(toggles.clone());
    crate::client_stages::declare_from_client(&state, &asked, [crate::client_stages::LESSONS]);
    assert!(client_holds_lessons(&state, &asked));
    assert!(!client_holds_lessons(&state, &other));
    toggles.mod_lesson_delivery = false;
    state.in_force.set_toggles(toggles);
    assert!(!client_holds_lessons(&state, &asked));
    Ok(())
}

fn routed(route: LessonRoute) -> LessonSnapshot {
    let mut snapshot = snapshot();
    for lesson in snapshot.by_project.values_mut().flatten() {
        lesson.route = route;
    }
    snapshot
}

#[test]
fn lessons_routed_standing_or_covered_are_not_selected() {
    for route in [LessonRoute::Standing, LessonRoute::Covered] {
        let snapshot = routed(route);
        assert!(select_for_prompt(request(&snapshot, &[])).is_empty());
    }
    let snapshot = routed(LessonRoute::Injection);
    assert_eq!(select_for_prompt(request(&snapshot, &[])).len(), 2);
}

#[test]
fn own_lesson_is_not_supplied_to_its_recording_session_and_is_to_another() {
    let mut snapshot = snapshot();
    if let Some(lesson) = snapshot
        .by_project
        .get_mut(&1)
        .and_then(|lessons| lessons.first_mut())
    {
        lesson.source_session = Some("s1".to_owned());
    }
    let own = super::select_counted(request(&snapshot, &[]));
    assert_eq!(own.lessons.iter().map(|l| l.id).collect::<Vec<_>>(), [2]);
    assert_eq!(own.tally.own, 1);
    let other = PromptLessons {
        session_id: "s2",
        ..request(&snapshot, &[])
    };
    assert_eq!(
        select_for_prompt(other)
            .iter()
            .map(|l| l.id)
            .collect::<Vec<_>>(),
        [1, 2]
    );
}

#[test]
fn own_lesson_is_not_supplied_when_it_is_the_only_one_and_the_reason_says_own() {
    let mut snapshot = snapshot();
    for lesson in snapshot.by_project.values_mut().flatten() {
        lesson.source_session = Some("S1".to_owned());
    }
    let own = super::select_counted(request(&snapshot, &[]));
    assert!(own.lessons.is_empty());
    assert_eq!(own.tally.reason(), super::supply_tally::SupplyReason::Own);
}

#[test]
fn supply_reason_every_match_held_by_its_situation_says_situation_held() {
    let tally = super::supply_tally::SupplyTally {
        pool: 3,
        below_floor: 1,
        situation_held: 2,
        ..Default::default()
    };
    assert_eq!(tally.reason().code(), "situation_held");
}

#[test]
fn supply_reason_every_match_too_unlikely_to_be_used_says_unlikely() {
    let tally = super::supply_tally::SupplyTally {
        pool: 3,
        below_floor: 1,
        unlikely: 2,
        ..Default::default()
    };
    assert_eq!(tally.reason().code(), "unlikely");
}

#[test]
fn supply_reason_every_match_waiting_for_its_situation_says_not_yet_or_no_answer() {
    for (not_yet, no_answer, reason) in [(2, 0, "not_yet"), (1, 1, "no_answer")] {
        let tally = super::supply_tally::SupplyTally {
            pool: 3,
            below_floor: 1,
            not_yet,
            no_answer,
            ..Default::default()
        };
        assert_eq!(tally.reason().code(), reason);
    }
}

#[test]
fn lessons_held_at_their_current_revision_are_not_selected() {
    let snapshot = snapshot();
    let current = [HeldTag {
        id: 1,
        revision: Some(1),
    }];
    let mut held = request(&snapshot, &[]);
    held.held_tags = &current;
    let chosen = select_for_prompt(held);
    assert_eq!(chosen.iter().map(|l| l.id).collect::<Vec<_>>(), vec![2]);
    assert_eq!(chosen[0].rev, 1);

    let snapshot = self::snapshot();
    let stale = [HeldTag {
        id: 1,
        revision: Some(0),
    }];
    let mut refresh = request(&snapshot, &[]);
    refresh.held_tags = &stale;
    assert_eq!(select_for_prompt(refresh).len(), 2);

    let snapshot = self::snapshot();
    let untagged_revision = [HeldTag {
        id: 1,
        revision: None,
    }];
    let mut legacy = request(&snapshot, &[]);
    legacy.held_tags = &untagged_revision;
    assert_eq!(select_for_prompt(legacy).len(), 1);
}

#[test]
fn already_present_names_routed_and_held_lessons() {
    let mut snapshot = snapshot();
    if let Some(lesson) = snapshot
        .by_project
        .get_mut(&1)
        .and_then(|lessons| lessons.get_mut(1))
    {
        lesson.route = LessonRoute::Covered;
    }
    assert_eq!(already_present_ids(&snapshot, "s1", Some(1)), vec![2]);
    snapshot.relevance.holdings().hold("s1", &[(1, 1)]);
    assert_eq!(already_present_ids(&snapshot, "s1", Some(1)), vec![1, 2]);
    assert_eq!(already_present_ids(&snapshot, "s2", Some(1)), vec![2]);
}

#[test]
fn tagged_in_body_maps_tags_to_held_revisions() {
    let snapshot = snapshot();
    let body = b"{\"text\":\"[lesson:1 rev:1] a [lesson:2 rev:9] b [lesson:77] c\"}";
    assert_eq!(tagged_in_body(&snapshot, Some(1), body), vec![(1, 1)]);
    assert!(tagged_in_body(&snapshot, Some(1), b"{}").is_empty());
}

#[test]
fn client_held_keeps_only_versions_that_match_the_current_text() {
    let snapshot = snapshot();
    let given = select_for_prompt(request(&snapshot, &[]));
    let mut versions: std::collections::HashMap<i64, String> =
        given.iter().map(|l| (l.id, l.revision.clone())).collect();
    versions.insert(2, "obsolete".into());
    assert_eq!(client_held(&snapshot, Some(1), &versions), vec![(1, 1)]);
}

fn snapshot() -> LessonSnapshot {
    let texts = [
        "run make fmt before committing",
        "name the toggle by what it does",
        "read the migration ledger first",
        "pin the browser version",
        "quote paths that hold spaces",
    ];
    let lessons = texts.map(|text| ("correction".to_owned(), text.to_owned()));
    LessonSnapshot::from_pairs([(1, lessons.to_vec())])
}

fn request<'a>(snapshot: &'a LessonSnapshot, held: &'a [i64]) -> PromptLessons<'a> {
    PromptLessons {
        snapshot,
        session_id: "s1",
        project_id: Some(1),
        prompt: "run make fmt, name the toggle and push the branch",
        now: worked_example::Now::default(),
        held,
        held_versions: None,
        placed_versions: None,
        held_tags: &[],
        limit: 5,
        content_only: false,
        audience: crate::lesson_cache::SessionAudience::Operator,
    }
}

#[test]
fn lessons_for_a_prompt_carry_their_ids_and_are_given_once() {
    let snapshot = snapshot();
    let first = select_for_prompt(request(&snapshot, &[]));
    assert_eq!(first.len(), 2);
    assert_eq!(select_for_prompt(request(&snapshot, &[])).len(), 2);
    snapshot
        .relevance
        .holdings()
        .hold("s1", &[(first[0].id, first[0].rev)]);
    let second = select_for_prompt(request(&snapshot, &[]));
    assert_eq!(second.len(), 1);
    assert_eq!(second[0].id, first[1].id);
}

#[test]
fn changed_revision_and_compaction_can_refresh_retained_lessons() {
    let snapshot = snapshot();
    let first = select_for_prompt(request(&snapshot, &[]));
    let versions = first.iter().map(|l| (l.id, l.revision.clone())).collect();
    let mut held = request(&snapshot, &[]);
    held.held_versions = Some(&versions);
    assert!(select_for_prompt(held).is_empty());
    let stale = first.iter().map(|l| (l.id, "obsolete".into())).collect();
    let mut refresh = request(&snapshot, &[]);
    refresh.held_versions = Some(&stale);
    assert_eq!(select_for_prompt(refresh).len(), 2);
    snapshot.relevance.holdings().forget("s1");
    assert_eq!(select_for_prompt(request(&snapshot, &[])).len(), 2);
}

#[test]
fn faded_placement_is_left_out_before_ranking_only_when_requested() {
    use crate::lesson_cache::supply_hold::{self, AskedBy, K_TURNS, LessonNews};

    let snapshot = snapshot();
    let session = uuid::Uuid::new_v4().to_string();
    let ask = || PromptLessons {
        session_id: &session,
        ..request(&snapshot, &[])
    };
    supply_hold::note_lessons(&session, &[(1, 1)], LessonNews::Supplied(None));
    for turn in 0..=K_TURNS {
        supply_hold::asked(&session, AskedBy::ForPrompt, &turn.to_string());
    }
    let before = select_counted(ask());
    assert!(before.lessons.iter().any(|lesson| lesson.id == 1));
    let versions = before
        .lessons
        .into_iter()
        .map(|lesson| (lesson.id, lesson.revision))
        .collect();
    let filtered = select_counted(PromptLessons {
        placed_versions: Some(&versions),
        ..ask()
    });
    assert!(filtered.lessons.is_empty());
    assert!(
        filtered
            .tally
            .considered
            .iter()
            .all(|item| item.lesson_id != 1)
    );
    assert!(select_for_prompt(ask()).iter().any(|lesson| lesson.id == 1));
}

#[test]
fn relevant_installed_procedure_is_offered_without_claiming_content_delivery() -> anyhow::Result<()>
{
    let snapshot = LessonSnapshot::from_topic_fixtures(
        1,
        vec![
            (
                "database migration rollout",
                Some("database-migrations"),
                true,
            ),
            ("CSS animation timing", Some("motion"), true),
        ],
    );
    let topics = super::topic_holdings_tests::catalog(&snapshot, "s1", "review database migration");
    assert_eq!(
        topics,
        ["database-migrations — seen before: database migration rollout · lesson 1"]
    );
    Ok(())
}

#[test]
fn a_prompt_matching_no_topic_names_none() {
    let snapshot = LessonSnapshot::from_topic_fixtures(
        1,
        vec![("CSS animation timing", Some("motion"), true)],
    );
    assert!(
        super::topic_holdings_tests::catalog(&snapshot, "s1", "rename the config field").is_empty()
    );
}

#[test]
fn lessons_the_client_holds_are_not_sent_again() {
    let snapshot = snapshot();
    let all = select_for_prompt(request(&snapshot, &[]));
    let fresh = self::snapshot();
    let held = vec![all[0].id];
    let remaining = select_for_prompt(request(&fresh, &held));
    assert_eq!(remaining.len(), 1);
    assert_ne!(remaining[0].id, all[0].id);
}

const TOPICED_PROMPT: &str = "is the untopiced lesson or the topiced lesson with a skill";

fn topiced_request(snapshot: &LessonSnapshot) -> PromptLessons<'_> {
    PromptLessons {
        prompt: TOPICED_PROMPT,
        content_only: true,
        audience: crate::lesson_cache::SessionAudience::Operator,
        ..request(snapshot, &[])
    }
}

fn delivered_texts(snapshot: &LessonSnapshot) -> Vec<String> {
    let mut texts: Vec<String> = select_for_prompt(topiced_request(snapshot))
        .into_iter()
        .map(|lesson| lesson.text)
        .collect();
    texts.sort();
    texts
}

#[test]
fn topiced_lesson_without_an_installed_skill_is_delivered_in_content_only_mode() {
    let snapshot = LessonSnapshot::from_topic_fixtures(
        1,
        vec![
            ("untopiced lesson", None, false),
            ("topiced lesson with no skill", Some("deploys"), false),
        ],
    );
    assert_eq!(
        delivered_texts(&snapshot),
        vec!["topiced lesson with no skill", "untopiced lesson"]
    );
}

#[test]
fn topiced_lesson_with_an_installed_skill_is_withheld_in_content_only_mode() {
    let snapshot = LessonSnapshot::from_topic_fixtures(
        1,
        vec![
            ("untopiced lesson", None, false),
            ("topiced lesson with a skill", Some("migrations"), true),
            ("topiced lesson with no skill", Some("deploys"), false),
        ],
    );
    assert_eq!(
        delivered_texts(&snapshot),
        vec!["topiced lesson with no skill", "untopiced lesson"]
    );
}

#[test]
fn withheld_topiced_lesson_is_delivered_when_content_only_is_off() {
    let snapshot = LessonSnapshot::from_topic_fixtures(
        1,
        vec![("topiced lesson with a skill", Some("migrations"), true)],
    );
    let delivered = select_for_prompt(PromptLessons {
        content_only: false,
        ..topiced_request(&snapshot)
    });
    assert_eq!(delivered.len(), 1);
}
