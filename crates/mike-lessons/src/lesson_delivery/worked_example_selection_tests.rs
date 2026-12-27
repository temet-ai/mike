use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::considered::ConsideredRow;
use super::supply_tally::SupplyReason;
use super::worked_example::Now;
use super::{PromptLessons, PromptSelection, PromptTopics, select_counted, topics_for_prompt};
use crate::extract::request::TurnOrigin;
use crate::lesson_cache::relevance::VectorsKey;
use crate::lesson_cache::scores::chosen_choice;
use crate::lesson_cache::selection_model::{Cut, Cuts, INPUTS, Priors};
use crate::lesson_cache::{
    ActiveSelection, ChangeMark, DrawShares, Keep, KeepBar, LeftAt, LessonRoute, SelectionModel,
    SessionAudience,
};
use crate::lesson_worker::{InjectableLesson, LessonSnapshot};
use crate::reminders::session_lessons::{SessionLessonsRequest, apply_session_lessons_counted};
use crate::reminders::test_support::noop_push_deps;
use crate::reminders::{RemindersConfig, RemindersOutcome};
use crate::store::models::RequestId;

const PROJECT: i64 = 1;
const EXAMPLE: i64 = 1;
const RULE: i64 = 2;
const EXAMPLE_TEXT: &str = "Previously, when a Linux build stalls on a stale lock file, \
     find its owner with fuser and end that process. Verified by a finished build. Limits: one host.";
const RULE_TEXT: &str = "Send the Linux build log to the shared folder";
const STALLED: &str = "the Linux build stalls on a stale lock file";

fn snapshot(rule: &str) -> LessonSnapshot {
    LessonSnapshot::from_topic_fixtures(
        PROJECT,
        vec![
            (EXAMPLE_TEXT, Some("technique:stale-lock"), false),
            (rule, None, false),
            ("Name the toggle by what it does", None, false),
            ("Quote paths that hold spaces", None, false),
        ],
    )
}

fn change(snapshot: &mut LessonSnapshot, id: i64, change: impl Fn(&mut InjectableLesson)) {
    let lessons = snapshot.by_project.values_mut().flatten();
    lessons.filter(|lesson| lesson.id == id).for_each(change);
}

fn now(prompt: &str) -> Now<'_> {
    Now {
        prompt,
        ..Now::default()
    }
}

fn select(snapshot: &LessonSnapshot, now: Now<'_>, limit: usize) -> PromptSelection {
    let session = Uuid::new_v4().to_string();
    select_in(snapshot, &session, now, limit)
}

fn select_in(
    snapshot: &LessonSnapshot,
    session_id: &str,
    now: Now<'_>,
    limit: usize,
) -> PromptSelection {
    select_counted(PromptLessons {
        snapshot,
        session_id,
        project_id: Some(PROJECT),
        prompt: now.prompt,
        now,
        held: &[],
        held_versions: None,
        placed_versions: None,
        held_tags: &[],
        limit,
        content_only: true,
        audience: SessionAudience::Operator,
    })
}

fn ids(selection: &PromptSelection) -> Vec<i64> {
    let mut ids: Vec<i64> = selection.lessons.iter().map(|lesson| lesson.id).collect();
    ids.sort_unstable();
    ids
}

#[test]
fn example_goes_out_beside_a_lesson_when_its_situation_is_there() {
    let selection = select(&snapshot(RULE_TEXT), now(STALLED), 5);
    assert_eq!(ids(&selection), [EXAMPLE, RULE]);
    assert_eq!(selection.tally.supplied, 2);
}

#[test]
fn example_stays_out_of_ordinary_work_and_is_not_counted() {
    let selection = select(&snapshot(RULE_TEXT), now("start the Linux build"), 5);
    assert_eq!(ids(&selection), [RULE]);
    assert_eq!(selection.tally.pool, 3);
}

#[test]
fn example_never_takes_the_place_of_a_lesson() {
    let snapshot = snapshot(RULE_TEXT);
    let selection = select(&snapshot, now(STALLED), 1);
    assert_eq!(ids(&selection), [RULE]);
    assert_eq!(selection.tally.over_budget, 1);
}

fn keeps_every_lesson() -> ActiveSelection {
    let keep = Cut {
        hold_below: None,
        keep: Some(Keep {
            from: 0.0,
            bar: KeepBar::default(),
        }),
    };
    let cuts = Cuts {
        warm: keep,
        cold: keep,
    };
    ActiveSelection {
        fit_id: 1,
        learnt_until: Utc::now(),
        model: SelectionModel::new(vec![0.0; INPUTS], None, Priors::EVEN, cuts),
    }
}

#[test]
fn example_that_goes_out_is_still_asked_about_when_a_fit_keeps_lessons() {
    let snapshot = snapshot(RULE_TEXT);
    let relevance = &snapshot.relevance;
    relevance.replace_model(Some(keeps_every_lesson()));
    relevance.replace_provable(HashSet::from([EXAMPLE, RULE]));
    let session = Uuid::new_v4().to_string();
    let selection = select_in(&snapshot, &session, now(STALLED), 5);
    assert_eq!(ids(&selection), [EXAMPLE, RULE]);
    let kept_by_the_fit = |id: i64| {
        let mut rows = selection.tally.considered.iter();
        rows.find(|row| row.lesson_id == id && row.left_at == LeftAt::Chosen)
            .map(ConsideredRow::is_kept_by_the_fit)
    };
    assert_eq!(kept_by_the_fit(RULE), Some(true));
    assert_eq!(kept_by_the_fit(EXAMPLE), Some(false));
    let judged = |id| chosen_choice(&session, id).map(|choice| choice.selection.is_some());
    assert_eq!((judged(RULE), judged(EXAMPLE)), (Some(true), Some(false)));
}

#[tokio::test]
async fn example_below_the_match_is_never_drawn() {
    let snapshot = snapshot(RULE_TEXT);
    let relevance = &snapshot.relevance;
    let documents: HashMap<i64, Vec<f32>> = (1..=4)
        .map(|id| {
            let near = if id == RULE { 1.0 } else { 0.0 };
            (id, vec![near, 1.0 - near])
        })
        .collect();
    let key = VectorsKey {
        model_name: "m".to_owned(),
        fingerprint: ChangeMark::default(),
        eligible: documents.keys().copied().collect(),
    };
    relevance.take_pending("m", Some((key, documents))).await;
    if let Some((query, _)) = relevance.query_to_embed(STALLED).await {
        relevance.cache_query("m", "m", query, vec![1.0, 0.0]).await;
    }
    relevance.replace_shares(DrawShares {
        below_the_match: 1.0,
        ..DrawShares::default()
    });
    let selection = select(&snapshot, now(STALLED), 5);
    assert_eq!(ids(&selection), [RULE, 3, 4], "every lesson is drawn");
    assert_eq!(selection.tally.below_floor, 1, "the example is not");
}

#[test]
fn example_whose_method_is_known_is_held() {
    let told = format!("{STALLED}, so find the owner with fuser");
    let cases = [
        now(&told),
        Now {
            earlier: "end the process that fuser names",
            ..now(STALLED)
        },
        Now {
            last_reply: "I ran fuser to find the process.",
            ..now(STALLED)
        },
        Now {
            done: r#"{"command":"fuser build.lock && kill $owner"}"#,
            ..now(STALLED)
        },
    ];
    for case in cases {
        let selection = select(&snapshot(RULE_TEXT), case, 5);
        assert_eq!(ids(&selection), [RULE], "{case:?}");
        assert_eq!(selection.tally.held, 1, "{case:?}");
    }
}

#[test]
fn example_a_rule_or_a_skill_already_gives_is_held() {
    let same = "On a stuck build find the owner of the lock with fuser and end its process";
    let mut standing = snapshot(same);
    change(&mut standing, RULE, |lesson| {
        lesson.route = LessonRoute::Standing;
    });
    let mut skill = snapshot(same);
    change(&mut skill, RULE, |lesson| {
        lesson.topic = Some("builds".to_owned());
    });
    skill.topic_withheld = Arc::new(HashSet::from([RULE]));
    for snapshot in [standing, skill] {
        let selection = select(&snapshot, now(STALLED), 5);
        assert!(selection.lessons.is_empty());
        assert_eq!(selection.tally.held, 1);
    }
    let beside = select(&snapshot(same), now(STALLED), 5);
    assert_eq!(ids(&beside), [RULE], "the lesson goes out and says it");
}

#[test]
fn example_the_session_has_or_made_is_not_offered() {
    let mut snapshot = snapshot(RULE_TEXT);
    let session = Uuid::new_v4().to_string();
    snapshot
        .relevance
        .holdings()
        .hold(&session, &[(EXAMPLE, 1)]);
    assert_eq!(
        ids(&select_in(&snapshot, &session, now(STALLED), 5)),
        [RULE]
    );
    let author = Uuid::new_v4().to_string();
    change(&mut snapshot, EXAMPLE, |lesson| {
        lesson.source_session = Some(author.clone());
    });
    let own = select_in(&snapshot, &author, now(STALLED), 5);
    assert_eq!((ids(&own), own.tally.own), (vec![RULE], 1));
}

#[test]
fn example_best_match_of_two_is_the_only_one_offered() {
    let other = "Previously, when a Linux build stalls, read the journal of its unit. \
                 Verified by a finished build. Limits: one host.";
    let mut snapshot = snapshot(other);
    change(&mut snapshot, RULE, |lesson| {
        lesson.topic = Some("technique:unit-journal".to_owned());
    });
    let both_match = now("the Linux build stalls on a stale lock");
    let selection = select(&snapshot, both_match, 5);
    assert_eq!(ids(&selection), [2]);
}

#[test]
fn examples_that_match_equally_take_turns_and_one_prompt_keeps_its_choice() {
    let other = "Previously, when a Linux build stalls on a stale lock file, read the journal of \
                 its unit. Verified by a finished build. Limits: one host.";
    let mut snapshot = snapshot(other);
    change(&mut snapshot, RULE, |lesson| {
        lesson.topic = Some("technique:unit-journal".to_owned());
    });
    let offered = |last_reply: &str| {
        let now = Now {
            last_reply,
            ..now(STALLED)
        };
        ids(&select_in(&snapshot, "equal-examples", now, 5))
    };
    let replies: Vec<String> = (0..200).map(|n| format!("Looked at shard {n}.")).collect();
    let (one, two) = replies
        .iter()
        .map(|reply| offered(reply))
        .partition::<Vec<_>, _>(|ids| *ids == [EXAMPLE]);
    assert!(two.iter().all(|ids| *ids == [RULE]), "one at a time");
    assert!((70..130).contains(&one.len()), "{} of 200", one.len());
    assert_eq!(offered(&replies[0]), offered(&replies[0]));
}

#[test]
fn example_is_never_a_topic_line() {
    let mut snapshot = snapshot(RULE_TEXT);
    snapshot.topic_withheld = Arc::new(HashSet::from([EXAMPLE]));
    let topics = topics_for_prompt(PromptTopics {
        snapshot: &snapshot,
        session: &Uuid::new_v4().to_string(),
        project_id: Some(PROJECT),
        prompt: STALLED,
        limit: 3,
        audience: SessionAudience::Operator,
    });
    assert!(topics.is_empty(), "{topics:?}");
    assert_eq!(ids(&select(&snapshot, now(STALLED), 5)), [RULE]);
}

#[test]
fn lesson_the_prompt_already_states_is_held() {
    let snapshot = snapshot(RULE_TEXT);
    let told = "Start the build. Send the Linux build log to the shared folder.";
    let selection = select(&snapshot, now(told), 5);
    assert!(selection.lessons.is_empty(), "{:?}", ids(&selection));
    assert_eq!(selection.tally.held, 1);
    let turned = "Start the build. Do not send the Linux build log to the shared folder.";
    assert_eq!(ids(&select(&snapshot, now(turned), 5)), [RULE]);
}

async fn proxied(snapshot: &LessonSnapshot, messages: Value) -> anyhow::Result<Vec<i64>> {
    let body = serde_json::to_vec(&json!({ "messages": messages }))?;
    let cfg = RemindersConfig {
        inject_lessons: true,
        max_lessons_to_inject: 5,
        ..Default::default()
    };
    let counted = apply_session_lessons_counted(
        SessionLessonsRequest {
            body_bytes: &body,
            session_id: &Uuid::new_v4().to_string(),
            project_id: Some(PROJECT),
            is_tool_loop: false,
            turn_origin: &TurnOrigin::Primary,
            snapshot,
            cfg: &cfg,
            recall_injector_enabled: true,
            request_id: RequestId::next(),
            push_deps: &noop_push_deps(),
            audience: SessionAudience::Operator,
        },
        &[],
        None,
    )
    .await;
    match counted.outcome {
        RemindersOutcome::Appended {
            mut source_finding_ids,
            ..
        } => {
            source_finding_ids.sort_unstable();
            Ok(source_finding_ids)
        }
        RemindersOutcome::Unchanged => {
            let reason = counted.supply.map(|supply| supply.reason());
            anyhow::ensure!(reason != Some(SupplyReason::Supplied), "supplied nothing");
            Ok(Vec::new())
        }
        other => Err(anyhow::anyhow!("unexpected outcome {other:?}")),
    }
}

#[tokio::test]
async fn example_on_the_proxy_route_follows_the_same_filter() -> anyhow::Result<()> {
    let snapshot = snapshot(RULE_TEXT);
    let failed = json!({ "role": "assistant", "content": [
        { "type": "text", "text": "The Linux build stalls on a stale lock file." },
    ]});
    let looked = json!({ "role": "assistant", "content": [
        { "type": "text", "text": "The Linux build stalls on a stale lock file." },
        { "type": "tool_use", "name": "Bash", "input": { "command": "fuser build.lock; kill $owner" } },
    ]});
    let next = json!({ "role": "user", "content": "go on with the build" });
    let asked = json!({ "role": "user", "content": "build it" });
    let offered = proxied(&snapshot, json!([asked, failed, next])).await?;
    assert_eq!(offered, [EXAMPLE, RULE]);
    let done = proxied(&snapshot, json!([asked, looked, next])).await?;
    assert_eq!(done, [RULE]);
    Ok(())
}
