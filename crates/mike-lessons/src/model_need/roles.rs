// A launcher can assign a different person the job a reminder is about.
// This is evidence about placement, never evidence that the model learnt that job.
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::{Value, json};
use sqlx::PgPool;

use super::phase;

static BRIEF: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?im)^\s*you are the (author|reviewer|refiner|arbiter) of ([\w./-]+#[0-9]+)\.\s+Its ([a-z, ]{3,96}) are the other agents of this issue\b")
        .ok()
});

pub(super) fn assignment(prompt: &str) -> Option<(&str, &str)> {
    let mut found = BRIEF.as_ref()?.captures_iter(prompt);
    let one = found.next()?;
    if found.next().is_some() {
        return None;
    }
    let (_, [role, issue, peers]) = one.extract();
    let role = match role {
        "author" => "author",
        "reviewer" => "reviewer",
        "refiner" => "refiner",
        "arbiter" => "arbiter",
        _ => return None,
    };
    (!peers.split([',', ' ']).any(|other| other == role)).then_some((role, issue))
}

pub(super) fn key(cohort: &str, role: &str) -> String {
    format!("{cohort}/role/{role}")
}

pub(super) fn wrong_role(text: &str, prompt: &str) -> bool {
    let Some(brief) = BRIEF.as_ref().and_then(|re| re.captures(prompt)) else {
        return false;
    };
    let peers = &brief[3];
    phase::owner(text).is_some_and(|owner| peers.split([',', ' ']).any(|word| word == owner))
        && phase::misplaced(text, prompt)
}

const ROLES: &str = concat!(
    include_str!("eligible.sql"),
    r#"
, supplied AS MATERIALIZED (
    SELECT DISTINCT e.lesson_id, e.project_id, e.revision, e.text
      FROM eligible e
      JOIN memory.supplied_items i ON i.lesson_id = e.lesson_id AND i.item_kind='lesson'
      JOIN sessions.sessions s ON s.id=i.session_id AND s.kind='stage'
     WHERE e.source IN ('judge','harvester') AND e.named_file IS NULL
       AND e.text ~* '\m(refin(e|ing|ement)|reviewing)\M'
       AND e.revision = coalesce(i.lesson_revision,1)
       AND i.route <> 'standing' AND i.supplied_at >= $1 - interval '30 days'
       AND i.supplied_at < $1 AND e.words = regexp_replace(btrim(i.item_text),'\s+',' ','g')
), launched AS MATERIALIZED (
    SELECT t.start_request_id, t.session_id, t.id, t.closed_at, t.user_prompt, s.project_id,
           f.reply_window_segment_ids AS reply
      FROM memory.operator_turns t
      JOIN sessions.sessions s ON s.id=t.session_id
      JOIN memory.turn_facts f ON f.operator_turn_id=t.id
     WHERE s.kind='stage' AND t.project_id=s.project_id AND t.opened_by='launcher'
       AND t.project_id IN (SELECT project_id FROM supplied)
       AND t.created_at >= $1 - interval '30 days' AND t.closed_at < $1
       AND t.user_prompt LIKE '%are the other agents of this issue%'
       AND (jsonb_array_length(f.checks_run) > 0 OR cardinality(f.reply_window_segment_ids)>0
            OR t.reaction IN ('corrected','redirected'))
     ORDER BY t.id DESC LIMIT 1024
)
SELECT t.session_id,e.lesson_id,e.revision,e.text,t.start_request_id AS request_id,
       greatest(t.closed_at,reply_end.at) AS closed_at,t.user_prompt AS prompt,
       shown.at AS offered_at
  FROM launched t
  JOIN supplied e ON e.project_id=t.project_id
  CROSS JOIN LATERAL (
        SELECT max(reply.closed_at) AS at, bool_or(reply.closed_at IS NULL) AS pending
          FROM memory.operator_turns reply WHERE reply.id = ANY(t.reply)) reply_end
  CROSS JOIN LATERAL (
        SELECT min(g.exposed_at) AS at FROM memory.supplied_items i
        JOIN requests.requests r ON r.id=i.request_id
         AND (r.operator_turn_id=t.id OR r.operator_turn_id=ANY(t.reply))
        JOIN decisions.lesson_receipts g ON g.supplied_item_id=i.id AND g.exposed_at < $1 AND g.recorded_at < $1 AND g.available_at < $1
        WHERE i.session_id=t.session_id AND i.lesson_id=e.lesson_id
          AND i.route <> 'standing' AND i.supplied_at < greatest(t.closed_at,reply_end.at)
          AND e.revision=coalesce(i.lesson_revision,1)
          AND e.text=trim(i.item_text)) shown
 WHERE reply_end.pending IS NOT TRUE AND greatest(t.closed_at,reply_end.at)<$1
   AND NOT EXISTS (SELECT 1 FROM decisions.lesson_draws d
                    WHERE d.session_id=t.session_id AND d.lesson_id=e.lesson_id AND d.stage<>'model_need')
"#
);

#[derive(sqlx::FromRow)]
struct Launch {
    session_id: i64,
    lesson_id: i64,
    revision: i32,
    request_id: i64,
    closed_at: DateTime<Utc>,
    text: String,
    prompt: String,
    offered_at: Option<DateTime<Utc>>,
}

impl Launch {
    fn observed(self) -> Option<Value> {
        let (role, issue) = assignment(&self.prompt)?;
        if !wrong_role(&self.text, &self.prompt) {
            return None;
        }
        Some(json!({
            "session_id":self.session_id, "lesson_id":self.lesson_id, "revision":self.revision,
            "request_id":self.request_id, "at":self.closed_at, "had_by":self.closed_at,
            "role":role, "issue":issue, "outcome":"did", "offered_at":self.offered_at,
            "basis":if self.offered_at.is_some() {"other_given"} else {"other_absent"},
        }))
    }
}

pub(super) async fn observed(
    pool: &PgPool,
    until: DateTime<Utc>,
) -> Result<Vec<Value>, sqlx::Error> {
    let rows: Vec<Launch> = sqlx::query_as(ROLES).bind(until).fetch_all(pool).await?;
    Ok(rows.into_iter().filter_map(Launch::observed).collect())
}
