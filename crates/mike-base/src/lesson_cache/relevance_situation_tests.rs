use super::*;
use crate::lesson_cache::scores::chosen_choice;
use crate::lesson_cache::situation::{Choice, LessonSituation};

const MODEL: &str = "http://embedder:model";
const QUERY: &str = "cargo test";
const USED: [f32; 2] = [1.0, 0.0];
const NOT_USED: [f32; 2] = [0.0, 1.0];
const FIRST: i64 = 1;
const SECOND: i64 = 2;
const BEST_TEXT: i64 = 3;

fn snapshot() -> LessonSnapshot {
    LessonSnapshot::from_pairs([(
        1,
        vec![
            ("correction".into(), "Run cargo test alpha one two".into()),
            ("correction".into(), "Run cargo test beta one two".into()),
            ("correction".into(), "cargo test".into()),
        ],
    )])
}

fn history(lesson_id: i64, used_n: i32, not_used_n: i32) -> LessonSituation {
    LessonSituation {
        lesson_id,
        used_mean: (used_n > 0).then(|| USED.to_vec()),
        used_n,
        not_used_mean: (not_used_n > 0).then(|| NOT_USED.to_vec()),
        not_used_n,
    }
}

async fn cache_with(rows: Vec<LessonSituation>) -> LessonRelevance {
    let cache = LessonRelevance::default();
    cache.take_pending(MODEL, None).await;
    cache.replace_situations(MODEL, rows).await;
    cache
}

async fn in_state(cache: &LessonRelevance, session: &str, state: [f32; 2]) -> bool {
    let wanted = WantedState::new(session, QUERY, "run the tests");
    cache.note_state(MODEL, &wanted, &state, &[]).await
}

fn select<'a>(
    cache: &LessonRelevance,
    lessons: &'a LessonSnapshot,
    session: &str,
) -> Selection<'a> {
    let candidates: Vec<_> = lessons.for_project(Some(1)).iter().collect();
    cache.select_counted(
        &candidates,
        Ask {
            session,
            query: QUERY,
            match_on: MatchOn::Query,
            limit: 5,
            audience: SessionAudience::Operator,
        },
    )
}

fn ids(selection: &Selection<'_>) -> Vec<i64> {
    selection.chosen.iter().map(|lesson| lesson.id).collect()
}

#[tokio::test]
async fn select_lesson_with_six_judged_nearer_not_used_mean_holds_it_back() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(BEST_TEXT, 2, 4)]).await;
    assert!(in_state(&cache, "nearer-not-used", [0.4, 0.6]).await);
    let selection = select(&cache, &lessons, "nearer-not-used");
    assert_eq!(ids(&selection), vec![FIRST, SECOND]);
    assert_eq!(selection.situation_held, 1);
    assert_eq!(selection.below_floor, 0);
    assert_eq!(selection.over_budget, 0);
}

#[tokio::test]
async fn select_lesson_with_six_judged_nearer_used_mean_ranks_by_situation_before_text_lessons() {
    let lessons = snapshot();
    let mut nearest = history(SECOND, 4, 2);
    nearest.used_mean = Some(vec![0.9, 0.1]);
    let cache = cache_with(vec![history(FIRST, 4, 2), nearest]).await;
    assert!(in_state(&cache, "nearer-used", [0.9, 0.1]).await);
    let selection = select(&cache, &lessons, "nearer-used");
    assert_eq!(ids(&selection), vec![SECOND, FIRST, BEST_TEXT]);
    assert_eq!(selection.situation_held, 0);
}

#[tokio::test]
async fn select_lesson_with_five_judged_keeps_text_rule() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(BEST_TEXT, 1, 4)]).await;
    assert!(in_state(&cache, "five-judged", NOT_USED).await);
    let selection = select(&cache, &lessons, "five-judged");
    assert_eq!(ids(&selection), vec![BEST_TEXT, FIRST, SECOND]);
}

#[tokio::test]
async fn select_lesson_scored_just_below_zero_is_still_supplied() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(BEST_TEXT, 2, 4)]).await;
    assert!(in_state(&cache, "just-below-zero", [0.681_66, 0.731_66]).await);
    let selection = select(&cache, &lessons, "just-below-zero");
    assert_eq!(selection.situation_held, 0);
    assert_eq!(ids(&selection), vec![BEST_TEXT, FIRST, SECOND]);
    let score = chosen_choice("just-below-zero", BEST_TEXT).and_then(|choice| choice.situation);
    assert!(
        score.is_some_and(|score| (score + 0.05).abs() < 1e-3),
        "{score:?}"
    );
}

#[tokio::test]
async fn select_lesson_scored_past_the_cut_off_is_held_back() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(BEST_TEXT, 2, 4)]).await;
    assert!(in_state(&cache, "past-the-cut-off", [0.649_97, 0.759_96]).await);
    assert_eq!(
        select(&cache, &lessons, "past-the-cut-off").situation_held,
        1
    );
}

#[tokio::test]
async fn select_lesson_never_used_in_nineteen_judged_keeps_text_rule() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(BEST_TEXT, 0, 19)]).await;
    assert!(in_state(&cache, "nineteen-unused", NOT_USED).await);
    let selection = select(&cache, &lessons, "nineteen-unused");
    assert_eq!(selection.situation_held, 0);
    assert_eq!(ids(&selection), vec![BEST_TEXT, FIRST, SECOND]);
    assert_eq!(
        chosen_choice("nineteen-unused", BEST_TEXT),
        Some(Choice::TEXT)
    );
}

#[tokio::test]
async fn select_lesson_never_used_in_twenty_judged_holds_it_back() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(BEST_TEXT, 0, 20)]).await;
    assert!(in_state(&cache, "never-used", USED).await);
    let selection = select(&cache, &lessons, "never-used");
    assert_eq!(ids(&selection), vec![FIRST, SECOND]);
    assert_eq!(selection.situation_held, 1);
}

#[tokio::test]
async fn select_lesson_always_used_ranks_by_its_used_mean() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(SECOND, 6, 0)]).await;
    assert!(in_state(&cache, "always-used", [0.5, 0.5]).await);
    let selection = select(&cache, &lessons, "always-used");
    assert_eq!(ids(&selection), vec![SECOND, BEST_TEXT, FIRST]);
}

#[tokio::test]
async fn select_without_session_state_uses_text_rule() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(BEST_TEXT, 0, 20)]).await;
    assert!(in_state(&cache, "another-session", USED).await);
    let selection = select(&cache, &lessons, "no-state");
    assert_eq!(ids(&selection), vec![BEST_TEXT, FIRST, SECOND]);
}

#[tokio::test]
async fn select_with_the_state_of_an_earlier_prompt_uses_text_rule() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(BEST_TEXT, 0, 20)]).await;
    let earlier = WantedState::new("moved-on", "another question", "another question");
    assert!(cache.note_state(MODEL, &earlier, &USED, &[]).await);
    let selection = select(&cache, &lessons, "moved-on");
    assert_eq!(ids(&selection), vec![BEST_TEXT, FIRST, SECOND]);
}

#[tokio::test]
async fn select_records_rule_and_situation_score_in_choice_memo() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(SECOND, 3, 3)]).await;
    assert!(in_state(&cache, "choice-memo", USED).await);
    select(&cache, &lessons, "choice-memo");
    assert_eq!(
        chosen_choice("choice-memo", SECOND),
        Some(Choice::by_situation(1.0))
    );
    assert_eq!(chosen_choice("choice-memo", BEST_TEXT), Some(Choice::TEXT));
    assert_eq!(chosen_choice("choice-memo", 99), None);
}

#[tokio::test]
async fn note_state_on_another_model_is_refused_and_a_model_change_clears_it() {
    let lessons = snapshot();
    let cache = cache_with(vec![history(BEST_TEXT, 0, 20)]).await;
    let wanted = WantedState::new("model-change", QUERY, "run the tests");
    assert!(!cache.note_state("other", &wanted, &USED, &[]).await);
    assert!(in_state(&cache, "model-change", USED).await);
    cache.take_pending("other", None).await;
    assert!(cache.situations_due().await);
    let selection = select(&cache, &lessons, "model-change");
    assert_eq!(ids(&selection), vec![BEST_TEXT, FIRST, SECOND]);
}

#[tokio::test]
async fn want_state_keeps_the_newest_prompt_of_a_session_until_it_is_noted() {
    let cache = cache_with(Vec::new()).await;
    cache.want_state("wanting", "first question", "first question");
    cache.want_state("wanting", QUERY, "run the tests");
    let pending = cache.take_pending(MODEL, None).await;
    assert_eq!(
        pending.states,
        vec![WantedState::new("wanting", QUERY, "run the tests")]
    );
    assert!(in_state(&cache, "wanting", USED).await);
    cache.want_state("wanting", QUERY, "run the tests");
    assert!(cache.take_pending(MODEL, None).await.states.is_empty());
}

#[test]
fn mean_state_averages_the_prompt_with_the_earlier_turns() {
    let earlier = [vec![0.0, 1.0], vec![0.0, 1.0], vec![0.0, 0.0]];
    assert_eq!(mean_state(&[1.0, 0.0], &earlier), vec![0.25, 0.5]);
    assert_eq!(mean_state(&[1.0, 0.0], &[]), vec![1.0, 0.0]);
}

#[tokio::test]
async fn select_during_a_tool_step_keeps_the_situation_rule_of_the_prompts() {
    let lessons = snapshot();
    let candidates: Vec<_> = lessons.for_project(Some(1)).iter().collect();
    let cache = cache_with(vec![history(BEST_TEXT, 2, 4)]).await;
    assert!(in_state(&cache, "situation-in-step", [0.4, 0.6]).await);
    let step = "Bash cargo test";
    cache.state.lock().await.queries.clear();
    assert!(!cache.is_embedded(QUERY));
    let vector = vec![1.0, 0.0];
    assert!(
        cache
            .cache_query(MODEL, MODEL, fingerprint(step), vector)
            .await
    );
    let selection = cache.select_counted(
        &candidates,
        Ask {
            session: "situation-in-step",
            query: QUERY,
            match_on: MatchOn::QueryOrStep {
                step,
                held_at: &HashMap::new(),
                words_alone: false,
            },
            limit: 5,
            audience: SessionAudience::Operator,
        },
    );
    assert_eq!(ids(&selection), vec![FIRST, SECOND]);
    assert_eq!(selection.situation_held, 1);
}
