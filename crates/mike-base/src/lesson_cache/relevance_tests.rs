use super::*;
use crate::lesson_cache::marks::LessonOutcome;

fn op<'q>(session: &'q str, query: &'q str, limit: usize) -> Ask<'q> {
    Ask {
        session,
        query,
        match_on: MatchOn::Query,
        limit,
        audience: SessionAudience::Operator,
    }
}

#[test]
fn distinctive_task_terms_outweigh_repeated_project_boilerplate() {
    let snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![
            ("convention".into(), "project checks alpha".into()),
            ("convention".into(), "project checks beta".into()),
            ("convention".into(), "project checks gamma".into()),
            ("convention".into(), "project checks delta".into()),
            ("correction".into(), "cache invalidation".into()),
        ],
    )]);
    let candidates: Vec<_> = snapshot.for_project(Some(1)).iter().collect();
    let selected = snapshot
        .relevance
        .select(&candidates, op("session", "project checks cache", 1));
    assert_eq!(selected.len(), 1);
    assert_eq!(selected[0].text, "cache invalidation");
}

#[test]
fn lexical_matching_beats_recency_and_delivery_is_versioned() {
    let snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![
            ("correction".into(), "Use blue backgrounds".into()),
            (
                "correction".into(),
                "Reuse cargo test results before running cargo again".into(),
            ),
        ],
    )]);
    let cache = LessonRelevance::default();
    let selected = cache.select(
        &snapshot.for_project(Some(1)).iter().collect::<Vec<_>>(),
        op("session", "cargo test", 1),
    );
    assert!(selected[0].text.contains("cargo"));
    cache
        .holdings()
        .hold("session", &[(selected[0].id, selected[0].revision)]);
    let next = cache.select(
        &snapshot.for_project(Some(1)).iter().collect::<Vec<_>>(),
        op("session", "cargo test", 1),
    );
    assert!(next.is_empty());
    assert_eq!(
        cache.select(
            &snapshot.for_project(Some(1)).iter().collect::<Vec<_>>(),
            op("other", "cargo test", 1)
        )[0]
        .id,
        selected[0].id
    );
}

#[tokio::test]
async fn cached_semantics_retrieves_without_word_overlap() {
    let snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![
            ("correction".into(), "Blue backgrounds".into()),
            ("correction".into(), "Reuse verification evidence".into()),
        ],
    )]);
    let cache = LessonRelevance::default();
    {
        let mut state = cache.state.lock().await;
        state
            .queries
            .insert(fingerprint("avoid duplicate checks"), vec![1.0, 0.0]);
        state.documents.insert(2, vec![1.0, 0.0]);
    }
    assert_eq!(
        cache.select(
            &snapshot.for_project(Some(1)).iter().collect::<Vec<_>>(),
            op("session", "avoid duplicate checks", 1)
        )[0]
        .id,
        2
    );
}

#[tokio::test]
async fn word_overlap_with_another_meaning_supplies_nothing_once_the_query_is_embedded() {
    let snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![("correction".into(), "Grid charging of the battery".into())],
    )]);
    let candidates = snapshot.for_project(Some(1)).iter().collect::<Vec<_>>();
    let cache = LessonRelevance::default();
    assert_eq!(cache.select(&candidates, op("session", "grid", 1)).len(), 1);
    assert!(cache.query_to_embed("grid").await.is_some());
    {
        let mut state = cache.state.lock().await;
        state.queries.insert(fingerprint("grid"), vec![1.0, 0.0]);
        state.documents.insert(candidates[0].id, vec![0.3, 1.0]);
    }
    assert!(cache.query_to_embed("grid").await.is_none());
    assert!(
        cache
            .select(&candidates, op("session", "grid", 1))
            .is_empty()
    );
}

#[test]
fn pending_queries_are_bounded_and_repeated_queries_are_coalesced() {
    let mut state = State::default();
    for n in 0..256 {
        queue_query(&mut state, "session", &n.to_string(), "query");
    }
    queue_query(&mut state, "session", "1", "query");
    assert_eq!(state.pending.len(), QUERY_CAPACITY);
}

#[test]
fn a_held_lesson_is_not_offered_again_however_many_requests_pass() {
    let snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![("correction".into(), "Reuse cargo results".into())],
    )]);
    let cache = LessonRelevance::default();
    let candidates = snapshot.for_project(Some(1)).iter().collect::<Vec<_>>();
    let selected = cache.select(&candidates, op("session", "cargo", 1));
    cache
        .holdings()
        .hold("session", &[(selected[0].id, selected[0].revision)]);
    for _ in 0..100 {
        assert!(
            cache
                .select(&candidates, op("session", "cargo", 1))
                .is_empty()
        );
    }
    cache.holdings().forget("session");
    assert_eq!(
        cache.select(&candidates, op("session", "cargo", 1)).len(),
        1
    );
}

#[test]
fn long_queries_still_queue_in_bounded_chunks() {
    let mut state = State::default();
    queue_query(
        &mut state,
        "session",
        "long",
        &"current context ".repeat(2000),
    );
    assert_eq!(state.pending.len(), 1);
    assert!(state.pending[0].2.len() < 9000);
}

#[test]
fn supply_floor_weak_matches_supply_nothing_and_drop_far_below_best() {
    let snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![
            ("correction".into(), "cache invalidation".into()),
            (
                "correction".into(),
                format!("cache {}", "unrelated filler words here ".repeat(20)),
            ),
        ],
    )]);
    let candidates = snapshot.for_project(Some(1)).iter().collect::<Vec<_>>();
    let cache = LessonRelevance::default();
    let chosen = cache.select(&candidates, op("session", "cache invalidation", 5));
    assert_eq!(chosen.len(), 1);
    assert_eq!(chosen[0].text, "cache invalidation");
    let weak = cache.select(
        &candidates[1..],
        op(
            "session",
            &format!("cache {}", "other distinct terms ".repeat(30)),
            5,
        ),
    );
    assert!(weak.is_empty());
}

fn outcome(lesson_id: i64, judged: i64, used: i64) -> LessonOutcome {
    LessonOutcome {
        lesson_id,
        judged,
        used,
        corrected_anyway: 0,
        ignored: judged - used,
    }
}

async fn first_chosen(followed: i64, ignored: i64) -> anyhow::Result<i64> {
    let snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![
            ("correction".into(), "Run cargo test alpha".into()),
            ("correction".into(), "Run cargo test beta".into()),
        ],
    )]);
    let candidates = snapshot.for_project(Some(1)).iter().collect::<Vec<_>>();
    let cache = LessonRelevance::default();
    cache
        .replace_outcomes(vec![outcome(followed, 12, 11), outcome(ignored, 12, 0)])
        .await;
    let chosen = cache.select(&candidates, op("session", "cargo test", 1));
    let Some(first) = chosen.first() else {
        anyhow::bail!("nothing chosen for an equally matching pair");
    };
    Ok(first.id)
}

#[tokio::test]
async fn supply_order_equal_match_follows_outcome_record() -> anyhow::Result<()> {
    assert_eq!(first_chosen(1, 2).await?, 1);
    assert_eq!(first_chosen(2, 1).await?, 2);
    Ok(())
}

#[test]
fn outcome_weight_without_evidence_is_neutral_and_ignored_lessons_sink() {
    let outcomes = outcome::Outcomes::default();
    assert!((outcomes.weight(7) - 1.0).abs() < f32::EPSILON);
    assert!(outcome::factor(&outcome(7, 20, 0)) < 0.1);
    assert!(outcome::factor(&outcome(7, 20, 20)) > 1.9);
    assert!((outcome::factor(&outcome(7, 0, 0)) - 1.0).abs() < f32::EPSILON);
}

const REVIEWER: &str = "temet_work:reviewer";

fn audience_snapshot() -> LessonSnapshot {
    let mut snapshot = LessonSnapshot::from_pairs([(
        1,
        vec![
            ("correction".into(), "deploy check alpha".into()),
            ("correction".into(), "deploy check beta".into()),
            ("correction".into(), "deploy check gamma".into()),
            ("correction".into(), "deploy check delta".into()),
        ],
    )]);
    let audiences = [
        Some(LessonAudience::Operator),
        Some(LessonAudience::Any),
        None,
        Some(LessonAudience::StageRole(REVIEWER.to_owned())),
    ];
    if let Some(lessons) = snapshot.by_project.get_mut(&1) {
        for (lesson, audience) in lessons.iter_mut().zip(audiences) {
            lesson.audience = audience;
        }
    }
    snapshot
}

fn chosen_ids(audience: SessionAudience) -> Vec<i64> {
    let snapshot = audience_snapshot();
    let candidates: Vec<_> = snapshot.for_project(Some(1)).iter().collect();
    let mut ids: Vec<i64> = LessonRelevance::default()
        .select(
            &candidates,
            Ask {
                session: "session",
                query: "deploy check",
                match_on: MatchOn::Query,
                limit: 5,
                audience,
            },
        )
        .into_iter()
        .map(|lesson| lesson.id)
        .collect();
    ids.sort_unstable();
    ids
}

#[test]
fn audience_unattended_session_gets_only_any_lessons() {
    assert_eq!(chosen_ids(SessionAudience::Unattended), vec![2]);
}

#[test]
fn audience_operator_session_gets_operator_any_and_undecided_lessons() {
    assert_eq!(chosen_ids(SessionAudience::Operator), vec![1, 2, 3]);
}

fn stage(key: &str, attended: bool) -> SessionAudience {
    SessionAudience::Stage {
        key: key.to_owned(),
        attended,
    }
}

#[test]
fn audience_stage_session_with_the_key_gets_any_and_its_own_lessons() {
    assert_eq!(chosen_ids(stage(REVIEWER, false)), vec![2, 4]);
    assert_eq!(chosen_ids(stage(REVIEWER, true)), vec![1, 2, 3, 4]);
}

#[test]
fn audience_stage_session_with_another_key_gets_no_stage_role_lesson() {
    assert_eq!(chosen_ids(stage("temet_herdr:reviewer", false)), vec![2]);
    assert_eq!(chosen_ids(stage("temet_work:builder", true)), vec![1, 2, 3]);
}

#[test]
fn audience_stored_role_makes_a_stage_role_audience() {
    let stored = LessonAudience::of_stored(Some("stage_role"), Some(REVIEWER.to_owned()));
    assert_eq!(stored, Some(LessonAudience::StageRole(REVIEWER.to_owned())));
    assert_eq!(
        LessonAudience::of_stored(Some("any"), None),
        Some(LessonAudience::Any)
    );
    assert_eq!(LessonAudience::of_stored(Some("stage_role"), None), None);
}

static NONE_HELD: std::sync::LazyLock<HashMap<i64, f32>> = std::sync::LazyLock::new(HashMap::new);

fn during<'q>(query: &'q str, step: &'q str, words_alone: bool) -> Ask<'q> {
    Ask {
        match_on: MatchOn::QueryOrStep {
            step,
            held_at: &NONE_HELD,
            words_alone,
        },
        ..op("session", query, 1)
    }
}

fn prompt_and_step_lessons() -> LessonSnapshot {
    LessonSnapshot::from_pairs([(
        1,
        vec![
            ("correction".into(), "Release notes name the change".into()),
            ("correction".into(), "Stop the daemon with its unit".into()),
        ],
    )])
}

#[test]
fn select_step_about_another_lesson_ranks_it_above_the_prompts_lesson() {
    let snapshot = prompt_and_step_lessons();
    let candidates: Vec<_> = snapshot.for_project(Some(1)).iter().collect();
    let cache = LessonRelevance::default();
    let texts = |query, step| -> Vec<&str> {
        cache
            .select(&candidates, during(query, step, true))
            .iter()
            .map(|lesson| lesson.text.as_str())
            .collect()
    };
    let query = "polish release wording today please";
    assert_eq!(texts(query, ""), ["Release notes name the change"]);
    assert_eq!(
        texts(query, "Bash stop daemon unit"),
        ["Stop the daemon with its unit"]
    );
    assert_eq!(
        texts("", "Bash stop daemon unit"),
        ["Stop the daemon with its unit"]
    );
    assert!(texts("", "").is_empty());
}

async fn embed(cache: &LessonRelevance, text: &str, vector: [f32; 2]) {
    let cached = cache
        .cache_query("m", "m", fingerprint(text), vector.to_vec())
        .await;
    assert!(cached);
}

async fn cache_near_each(candidates: &[&InjectableLesson]) -> LessonRelevance {
    let cache = LessonRelevance::default();
    {
        let mut state = cache.state.lock().await;
        state.documents.insert(candidates[0].id, vec![0.3, 0.1]);
        state.documents.insert(candidates[1].id, vec![0.0, 1.0]);
    }
    embed(&cache, "prompt", [1.0, 0.0]).await;
    embed(&cache, "kill", [0.0, 1.0]).await;
    cache
}

#[tokio::test]
async fn select_step_embedded_beside_the_prompts_counts_the_nearer_vector() {
    let snapshot = prompt_and_step_lessons();
    let candidates: Vec<_> = snapshot.for_project(Some(1)).iter().collect();
    let cache = cache_near_each(&candidates).await;
    assert!(cache.is_embedded("kill"));
    assert!(!cache.is_embedded("never seen") && !cache.is_embedded(""));
    let chosen = |query, step| {
        cache
            .select_counted(&candidates, during(query, step, false))
            .chosen
            .first()
            .map(|lesson| lesson.id)
    };
    assert_eq!(chosen("prompt", "kill"), Some(candidates[1].id));
    assert_eq!(
        chosen("prompt", "Stop the daemon"),
        Some(candidates[0].id),
        "a step with no vector is left out, words and all"
    );
    assert_eq!(chosen("Release notes", "Stop the daemon"), None);
}

#[tokio::test]
async fn select_lesson_held_back_returns_only_on_a_clearly_better_match() {
    let snapshot = prompt_and_step_lessons();
    let candidates: Vec<_> = snapshot.for_project(Some(1)).iter().collect();
    let cache = cache_near_each(&candidates).await;
    for (held_at, returns) in [(0.80, true), (0.90, false), (f32::INFINITY, false)] {
        let held_at = HashMap::from([(candidates[1].id, held_at)]);
        let selection = cache.select_counted(
            &candidates,
            Ask {
                match_on: MatchOn::QueryOrStep {
                    step: "kill",
                    held_at: &held_at,
                    words_alone: false,
                },
                ..op("session", "", 1)
            },
        );
        let chosen: Vec<i64> = selection.chosen.iter().map(|lesson| lesson.id).collect();
        assert_eq!(chosen.contains(&candidates[1].id), returns, "{held_at:?}");
        assert_eq!(selection.held_back, usize::from(!returns));
    }
}

#[tokio::test]
async fn cache_query_full_cache_drops_the_vector_used_longest_ago() {
    let cache = LessonRelevance::default();
    embed(&cache, "prompt", [1.0, 0.0]).await;
    for step in 0..400 {
        assert!(cache.query_to_embed("prompt").await.is_none(), "{step}");
        embed(&cache, &format!("step {step}"), [0.0, 1.0]).await;
        assert!(cache.is_embedded("prompt"), "{step}");
        assert!(cache.is_embedded(&format!("step {step}")), "{step}");
    }
    assert!(cache.is_embedded("step 273"));
    assert!(!cache.is_embedded("step 272"));
}
