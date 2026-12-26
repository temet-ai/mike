use std::collections::{BTreeMap, VecDeque};
use std::sync::{Mutex, PoisonError};

use chrono::DateTime;
use uuid::Uuid;

use super::assessment::{Counts, Decision};
use super::evidence::Verdict;
use super::lesson::{Author, Lesson};
use super::prompt::{Answer, LessonAnswer};
use super::review::{Desk, Outcome, Reviewer, Unanswered};
use crate::analysis::{EmbeddingConfig, EmbeddingService};
use crate::scoped_work::Executor;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::project_review::ReviewClaim;
use crate::store::persistence::test_support::{seed_corrections, seed_machine};

const JUDGE: &str = "WITH n AS (
    SELECT gen_random_uuid() AS session FROM generate_series(1, $4::int)
), s AS (
    INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
    SELECT session, $1, now(), now() FROM n RETURNING id
), r AS (
    INSERT INTO requests.requests (session_id, project_id, method_id, path, is_streaming,
           message_count, is_tool_loop, status_id, params, last_user_message, human_prompt,
           turn_type_id, turn_origin_id, created_at, completed_at)
    SELECT s.id, $1, m.id, '/v1/messages', false, 1, false, st.id, '{}', '', '', tt.id, o.id,
           now(), now()
      FROM s, requests.methods m, requests.statuses st, requests.turn_types tt,
           requests.turn_origins o
     WHERE m.code = 'POST' AND st.code = 'complete' AND tt.code = 'user_prompt'
       AND o.code = 'primary'
    RETURNING id, session_id
), i AS (
    INSERT INTO memory.supplied_items (session_id, request_id, item_kind, lesson_id, route, item_text)
    SELECT r.session_id, r.id, 'lesson', l.id, 'proxy', l.text
      FROM r CROSS JOIN memory.lessons l WHERE l.id = ANY($2::bigint[]) RETURNING id
)
INSERT INTO decisions.lesson_receipts
       (supplied_item_id, revision, verdict, available_at, writer, source, source_key, exposed_at,
        evidence)
SELECT i.id, 1,
       CASE $3::text WHEN 'corrected_anyway' THEN 'ignored' WHEN 'came_back' THEN 'used' ELSE $3 END,
       at.settled, 'session',
       CASE $3 WHEN 'not_applicable' THEN 'lesson_moment_v1' ELSE 'lesson_action_v1' END,
       'tool:' || i.id, at.settled,
       CASE $3 WHEN 'not_applicable' THEN '{\"moment\": \"push\"}'::jsonb
               ELSE '{\"action\": \"cargo test --workspace\"}'::jsonb END
  FROM i, (SELECT now() - make_interval(mins => $5::int) AS settled) at
RETURNING supplied_item_id";

const GUESS: &str = "WITH taken_back AS (
    UPDATE decisions.lesson_receipts
       SET revision = revision + 1, verdict = NULL, unsettled = 'conflict'
     WHERE supplied_item_id = ANY($1)
    RETURNING supplied_item_id
)
INSERT INTO memory.supplied_item_verdicts
       (supplied_item_id, verdict, rationale, model, input_text, judged_at, hand_verdict,
        hand_checked_by, hand_checked_at)
SELECT supplied_item_id, 'ignored', 'a guess', $2, '', now() - interval '20 minutes', $3,
       CASE WHEN $3 IS NOT NULL THEN 'operator' END, CASE WHEN $3 IS NOT NULL THEN now() END
  FROM taken_back";

type Reply = Box<dyn Fn(&str) -> Result<Answer, Unanswered> + Send + Sync>;

#[derive(Default)]
pub struct Local {
    asked: Mutex<Vec<String>>,
    replies: Mutex<VecDeque<Reply>>,
}

fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    lock.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Local {
    pub fn next(&self, reply: impl Fn(&str) -> Result<Answer, Unanswered> + Send + Sync + 'static) {
        held(&self.replies).push_back(Box::new(reply));
    }

    pub fn refuses(&self) {
        self.next(|_| Err(Unanswered::Refused("no call is left".to_owned())));
    }

    pub fn asked(&self) -> Vec<String> {
        held(&self.asked).clone()
    }

    pub fn last(&self) -> String {
        held(&self.asked).last().cloned().unwrap_or_default()
    }
}

impl Reviewer for Local {
    fn model(&self) -> &str {
        "local-test"
    }

    async fn ask(&self, user: &str) -> Result<Answer, Unanswered> {
        held(&self.asked).push(user.to_owned());
        let reply = held(&self.replies).pop_front();
        reply.map_or_else(|| Ok(decide_all(user, Decision::Keep)), |reply| reply(user))
    }
}

pub fn to_decide(user: &str) -> Vec<i64> {
    user.split("Lessons to decide:")
        .nth(1)
        .and_then(|rest| rest.split("Settled lessons:").next())
        .unwrap_or_default()
        .lines()
        .filter_map(|line| line.strip_prefix('L')?.split(" r").next()?.parse().ok())
        .collect()
}

pub fn verdicts_in(user: &str) -> BTreeMap<i64, usize> {
    let section = user.split("## New verdicts").nth(1).unwrap_or_default();
    let mut seen = BTreeMap::new();
    for line in section.lines() {
        let settled = line.starts_with('L') && !line.contains(" r");
        if !settled && !line.starts_with("New verdicts:") {
            continue;
        }
        let listed = line.split("judged again").next().unwrap_or_default();
        let listed = listed
            .split("on an earlier text")
            .next()
            .unwrap_or_default();
        let listed = listed.split_once(':').map_or("", |(_, ids)| ids);
        for id in listed
            .split([' ', ';'])
            .filter_map(|word| word.parse().ok())
        {
            *seen.entry(id).or_default() += 1;
        }
    }
    seen
}

pub fn decision(lesson: i64, decision: Decision) -> LessonAnswer {
    LessonAnswer {
        lesson,
        decision,
        evidence: Vec::new(),
        reason: "as seen".to_owned(),
        text: String::new(),
        with: 0,
        question: String::new(),
        waits_for: String::new(),
    }
}

pub fn decide_all(user: &str, with: Decision) -> Answer {
    Answer {
        lessons: to_decide(user)
            .into_iter()
            .map(|lesson| decision(lesson, with))
            .collect(),
        ..Answer::default()
    }
}

pub fn generated(id: i64, counts: Counts) -> Lesson {
    Lesson {
        id,
        revision: 1,
        text: format!("Text of {id}."),
        author: Author::Generated,
        worked_example: false,
        active: true,
        own: true,
        counts,
        disputed: 0,
        rewordings: 0,
        in_rules_file: false,
        reach: "any".to_owned(),
        replaces: None,
        last: None,
    }
}

pub fn verdict(item_id: i64, lesson_id: i64, label: &str) -> Verdict {
    Verdict {
        item_id,
        judged_at: DateTime::UNIX_EPOCH,
        lesson_id,
        label: label.to_owned(),
        rationale: format!("why {item_id}"),
        quote: String::new(),
        disputes: false,
        of_current_text: true,
        revised: false,
        waiting: 0,
    }
}

pub fn dispute(item_id: i64, lesson_id: i64) -> Verdict {
    Verdict {
        quote: format!("words {item_id}"),
        disputes: true,
        ..verdict(item_id, lesson_id, "came_back")
    }
}

pub fn no_embedder() -> EmbeddingService {
    EmbeddingService::new(&EmbeddingConfig {
        enabled: false,
        url: "http://127.0.0.1:1".to_owned(),
        ..Default::default()
    })
}

pub async fn boot(persist: &PersistHandle) -> anyhow::Result<Executor> {
    let machine = Uuid::new_v4();
    seed_machine(persist.pool(), machine).await?;
    let boot_id = sqlx::query_scalar(
        "INSERT INTO state.boots (machine_uuid, boot_generation, db_tier, heartbeat_at)
         VALUES ($1, gen_random_uuid(), 'shared', now()) RETURNING id",
    )
    .bind(machine)
    .fetch_one(persist.pool())
    .await?;
    Ok(Executor { machine, boot_id })
}

pub async fn lessons(
    persist: &PersistHandle,
    project: i64,
    texts: &[String],
) -> anyhow::Result<Vec<i64>> {
    Ok(sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id, source_id, audience)
         SELECT $1, k.id, t.text, 2, s.id, 'any'
           FROM unnest($2::text[]) WITH ORDINALITY AS t(text, n), memory.lesson_kinds k,
                memory.lesson_sources s
          WHERE k.code = 'correction' AND s.code = 'harvester'
          ORDER BY t.n RETURNING id",
    )
    .bind(project)
    .bind(texts)
    .fetch_all(persist.pool())
    .await?)
}

pub struct Judged<'a> {
    pub project: i64,
    pub lessons: &'a [i64],
    pub label: &'a str,
    pub sessions: i32,
    pub minutes_ago: i32,
}

pub async fn judge(persist: &PersistHandle, judged: Judged<'_>) -> anyhow::Result<Vec<i64>> {
    let items: Vec<i64> = sqlx::query_scalar(JUDGE)
        .bind(judged.project)
        .bind(judged.lessons)
        .bind(judged.label)
        .bind(judged.sessions)
        .bind(judged.minutes_ago)
        .fetch_all(persist.pool())
        .await?;
    if ["corrected_anyway", "came_back"].contains(&judged.label) {
        seed_corrections(persist.pool(), &items).await?;
    }
    Ok(items)
}

pub async fn only_guessed(
    persist: &PersistHandle,
    items: &[i64],
    model: &str,
    by_hand: Option<&str>,
) -> anyhow::Result<()> {
    let guessed = sqlx::query(GUESS)
        .bind(items)
        .bind(model)
        .bind(by_hand)
        .execute(persist.pool())
        .await?
        .rows_affected();
    anyhow::ensure!(
        guessed == items.len() as u64,
        "{guessed} of {}",
        items.len()
    );
    Ok(())
}

pub async fn make_due(persist: &PersistHandle, project: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE state.project_work
            SET due_at = now() + CASE WHEN project_id = $1 THEN interval '-1 second'
                                      ELSE interval '1 day' END",
    )
    .bind(project)
    .execute(persist.pool())
    .await?;
    Ok(())
}

pub async fn claim(
    persist: &PersistHandle,
    executor: Executor,
) -> anyhow::Result<Option<ReviewClaim>> {
    Ok(persist.lessons().claim_project_review(executor).await?)
}

pub async fn review_once(
    persist: &PersistHandle,
    executor: Executor,
    embedding: &EmbeddingService,
    reviewer: &impl Reviewer,
) -> anyhow::Result<(i64, Outcome)> {
    let claim = claim(persist, executor)
        .await?
        .ok_or_else(|| anyhow::anyhow!("no project is due a review"))?;
    let desk = Desk {
        persist,
        embedding,
        max_chars: 500,
    };
    let outcome = desk.review(&claim, reviewer).await?;
    Ok((claim.work.project_id, outcome))
}
