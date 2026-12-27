use std::future::Future;
use std::pin::Pin;
use std::time::Instant;

use crate::decision_labels::sources;
use crate::store::persistence::{PersistError, PersistHandle};

use mike_base::llm::decisions::learning::replay::{self, Composer, Rebuilder};

pub(crate) fn install() {
    replay::install(composers());
    replay::install_rebuilders(rebuilders());
    sources::install(|persist| Box::pin(collect(persist)));
}

fn rebuilders() -> Vec<Rebuilder> {
    let mut rebuilders = mike_features::turn_examples::rebuild::rebuilders();
    rebuilders.extend(mike_features::point_evidence::rebuild::rebuilders());
    rebuilders.extend(mike_lessons::memory_keeper::pick_examples::rebuilders());
    rebuilders.extend(mike_lessons::rerank_nightly::used_results::rebuilders());
    rebuilders
}

fn composers() -> Vec<Composer> {
    let mut composers = mike_fleet::launch::fleet::learned::composers();
    composers.extend(mike_lessons::memory_keeper::pick::composers());
    composers.extend(mike_lessons::lesson_proposer::purpose_pick::composers());
    composers.extend(mike_base::llm::decisions::proposal_queue::composers());
    composers.extend(mike_lessons::lesson_proposer::skill_eval::pick::composers());
    composers.extend(mike_features::repeated_asks::composers());
    composers.extend(mike_lessons::semantic::tag_decide::composers());
    composers.extend(mike_lessons::rerank_nightly::search_decide::composers());
    composers.extend(mike_features::turn_examples::composers::composers());
    composers.extend(mike_features::point_evidence::composers::composers());
    composers.extend(mike_lessons::lesson_receipts::examples::composers());
    composers.extend(mike_lessons::lesson_step_learning::composers());
    composers.extend(mike_lessons::lesson_evidence::replayed::composers());
    composers.extend([
        Composer {
            point: "mail_reply_link",
            axis: "which",
            version: 1,
            effective: mike_fleet::api::mail_reply_link::effective,
        },
        Composer {
            point: "change_author",
            axis: "who",
            version: 1,
            effective: mike_fleet::change_record::watch::author_jev::effective,
        },
        Composer {
            point: "thread_status",
            axis: "finished",
            version: 1,
            effective: mike_fleet::work_threads::status_suggest::effective_finished,
        },
        Composer {
            point: "thread_status",
            axis: "parked",
            version: 1,
            effective: mike_fleet::work_threads::status_suggest::effective_parked,
        },
        Composer {
            point: "project_merge",
            axis: "same",
            version: 1,
            effective: crate::api::handlers::project_merge_suggest::effective,
        },
        Composer {
            point: "blocked_dialog",
            axis: "which",
            version: 1,
            effective: mike_fleet::launch::herdr::prompt::blocked_jev::effective,
        },
        Composer {
            point: "log_group",
            axis: "same",
            version: 1,
            effective: crate::wright::watch::logs_pairs::effective,
        },
    ]);
    composers.extend(mike_features::api::decisions_ask::composers());
    composers
}

type Collection<'a> = Pin<Box<dyn Future<Output = Result<(), PersistError>> + Send + 'a>>;

struct Source {
    name: &'static str,
    points: &'static [&'static str],
    collect: for<'a> fn(&'a PersistHandle) -> Collection<'a>,
}

macro_rules! source {
    ($name:literal, $sync:path) => {
        source!($name, $sync, &[$name])
    };
    ($name:literal, $sync:path, $points:expr) => {
        Source {
            name: $name,
            points: $points,
            collect: |persist| Box::pin(async move { $sync(persist).await.map(|_| ()) }),
        }
    };
}

const SOURCES: &[Source] = &[
    source!(
        "reviews",
        mike_features::point_evidence::sync::sync_blind_examples,
        REVIEWED
    ),
    source!(
        "turns",
        mike_features::turn_examples::sync,
        &["turn_judge", "correction_classifier"]
    ),
    source!(
        "supply_verdict",
        mike_lessons::lesson_receipts::examples::sync_supply_verdict_examples
    ),
    source!(
        "lesson_step",
        mike_lessons::lesson_step_learning::sync_lesson_step_examples,
        &["lesson_supply"]
    ),
    source!(
        "fleet",
        mike_fleet::launch::fleet::learned::sync,
        &[
            "fleet_stop_check",
            "fleet_wake_check",
            "fleet_triage",
            "fleet_commit_message",
            "fleet_effort",
            "gate_blame",
            "leaf_judge",
            "problem_solver",
            "needs_operator",
            "code_finding_keep",
            "docs_agent"
        ]
    ),
    source!(
        "behavior",
        mike_features::point_evidence::sync::sync_behavior_examples,
        &[
            "diagnostic_phrase",
            "directive",
            "prod_detect",
            "probe_session",
            "session_judge",
            "weasel_after",
            "label_prelabel"
        ]
    ),
    source!(
        "memory",
        mike_lessons::lesson_evidence::sync::sync_lesson_examples,
        &[
            "recall_topic",
            "lesson_shape",
            "lesson_audience",
            "topic_assign",
            "topic_merge",
            "lesson_relation",
            "lesson_relate",
            "proposal_order"
        ]
    ),
    source!(
        "proposal_order",
        mike_base::llm::decisions::proposal_said::sync
    ),
    source!(
        "thread_pick",
        mike_lessons::memory_keeper::pick_examples::sync_thread_pick_examples
    ),
    source!(
        "skill_trigger",
        mike_lessons::lesson_proposer::skill_eval::live::sync_skill_trigger_examples
    ),
    source!(
        "search_grade",
        mike_lessons::rerank_nightly::used_results::sync_search_grade_examples
    ),
    source!(
        "mail_reply_link",
        mike_fleet::api::mail_reply_link::evidence::sync
    ),
    source!(
        "thread_status",
        mike_fleet::work_threads::status_evidence::sync
    ),
    source!(
        "blocked_dialog",
        mike_fleet::launch::herdr::prompt::blocked_evidence::sync
    ),
    source!("log_group", crate::wright::watch::logs_evidence::sync),
    source!("project_merge", crate::project_pairs::decided::sync),
    source!(
        "semantic_tag",
        mike_lessons::semantic::pattern_examples::sync_semantic_tag_evidence
    ),
    source!(
        "repeats_group",
        mike_features::repeated_asks::examples::sync_repeats_group_examples
    ),
    source!(
        "session_observations",
        mike_base::llm::decisions::learning::observations::sync,
        REVIEWED
    ),
];

const REVIEWED: &[&str] = &[
    "lesson_supply",
    "supply_verdict",
    "turn_judge",
    "correction_classifier",
    "label_prelabel",
    "session_judge",
    "change_author",
    "mail_reply_link",
    "skill_trigger",
    "probe_session",
    "prod_detect",
    "directive",
    "diagnostic_phrase",
    "blocked_dialog",
    "log_group",
    "weasel_after",
    "thread_pick",
    "thread_status",
    "recall_topic",
    "lesson_shape",
    "lesson_audience",
    "topic_assign",
    "topic_merge",
    "lesson_relation",
    "lesson_relate",
    "proposal_order",
    "search_grade",
    "semantic_tag",
    "repeats_group",
    "project_merge",
    "fleet_stop_check",
    "fleet_wake_check",
    "fleet_triage",
    "fleet_commit_message",
    "fleet_effort",
    "gate_blame",
    "leaf_judge",
    "problem_solver",
    "needs_operator",
    "code_finding_keep",
    "docs_agent",
];

fn report_failure(name: &str, elapsed_ms: u128, error: &PersistError) {
    tracing::warn!(source = name, elapsed_ms, %error, "decision evidence collection failed");
}

async fn collect(persist: &PersistHandle) -> sources::Collected {
    let mut collected = sources::Collected::default();
    for source in SOURCES {
        let started = Instant::now();
        let name = source.name;
        let result = (source.collect)(persist).await;
        let elapsed_ms = started.elapsed().as_millis();
        match &result {
            Ok(()) => tracing::debug!(source = name, elapsed_ms, "collected decision evidence"),
            Err(error) => report_failure(name, elapsed_ms, error),
        }
        collected.source(name, source.points, result);
    }
    collected
}

#[cfg(test)]
#[path = "decision_cutoffs_tests.rs"]
mod cutoffs_tests;

#[cfg(test)]
mod tests {
    use std::collections::BTreeSet;

    use mike_base::llm::decisions::registry;
    use mike_base::store::persistence::test_support::TestDb;

    #[test]
    fn replay_has_one_composer_for_each_registered_operation() {
        let mut seen = BTreeSet::new();
        for item in super::composers() {
            assert!(item.version > 0);
            assert!(registry::get(item.point).is_some(), "{item:?}");
            assert!(seen.insert((item.point, item.axis)), "{item:?}");
        }
        for (point, axis) in &seen {
            assert!(
                *axis == "*" || !seen.contains(&(point, "*")),
                "{point} {axis}"
            );
        }
        let collectors: BTreeSet<_> = super::SOURCES.iter().map(|s| s.name).collect();
        assert_eq!(collectors.len(), super::SOURCES.len());
        let supported = super::SOURCES
            .iter()
            .flat_map(|s| s.points.iter().copied())
            .collect::<BTreeSet<_>>();
        let expected = registry::POINTS
            .iter()
            .map(|s| s.point)
            .collect::<BTreeSet<_>>();
        assert_eq!(supported, expected);
    }

    #[tokio::test]
    async fn the_hourly_pass_works_before_the_first_session() -> anyhow::Result<()> {
        let Some(factory) = TestDb::bootstrap().await? else {
            return Ok(());
        };
        let db = factory.acquire_isolated().await?;
        let persist = db.persist().await?;
        super::install();
        let collected = super::collect(&persist).await;
        assert!(collected.errors().is_empty(), "{:?}", collected.errors());
        let rows = sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT s.point FROM decisions.learning_sources s
              WHERE s.role = 'fit' AND s.whole_point
                AND EXISTS (
                    SELECT 1 FROM decisions.learning_policies p
                     WHERE p.point = s.point AND (p.cutoffs IS NOT NULL OR p.whole_call)
                       AND (s.axis = '*' OR p.axis IN (s.axis, '*')))",
        )
        .fetch_all(persist.pool())
        .await?;
        let ready = rows.iter().map(String::as_str).collect::<BTreeSet<_>>();
        let registered = registry::POINTS
            .iter()
            .map(|p| p.point)
            .collect::<BTreeSet<_>>();
        assert_eq!(ready, registered);
        let observed: Vec<String> = sqlx::query_scalar(
            "SELECT DISTINCT point FROM decisions.learning_sources
              WHERE source='session_observation_v1' AND writer='session' AND role='fit'
                AND NOT whole_point AND measured_outcome_version IS NULL",
        )
        .fetch_all(persist.pool())
        .await?;
        assert_eq!(
            observed.iter().map(String::as_str).collect::<BTreeSet<_>>(),
            registered
        );
        let automatic = sqlx::query_scalar::<_, String>(
            "SELECT DISTINCT s.point FROM decisions.learning_sources s
              WHERE s.role = 'fit' AND s.source NOT LIKE 'blind_check%'
                AND s.source <> 'session_observation_v1'
                AND EXISTS (
                    SELECT 1 FROM decisions.learning_policies p
                     WHERE p.point = s.point AND (p.cutoffs IS NOT NULL OR p.whole_call)
                       AND (s.axis = '*' OR p.axis IN (s.axis, '*')))",
        )
        .fetch_all(persist.pool())
        .await?;
        let automatic = automatic
            .iter()
            .map(String::as_str)
            .collect::<BTreeSet<_>>();
        let manual_only: Vec<_> = registered.difference(&automatic).collect();
        assert!(
            manual_only.is_empty(),
            "manual labels required for {manual_only:?}"
        );
        let biased: i64 = sqlx::query_scalar(
            "SELECT count(*) FROM decisions.learning_sources
              WHERE source = 'blind_check_hard' AND whole_point",
        )
        .fetch_one(persist.pool())
        .await?;
        assert_eq!(
            biased, 0,
            "oversampled blind checks cannot approve a release"
        );
        let examples: i64 = sqlx::query_scalar("SELECT count(*) FROM decisions.learning_examples")
            .fetch_one(persist.pool())
            .await?;
        assert_eq!(examples, 0);
        Ok(())
    }
}
