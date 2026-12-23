use chrono::{DateTime, Utc};

use super::repeats::{AskKind, PushbackPrompt};
use crate::store::persistence::PersistError;

const SLOW_MACHINE: &str = concat!(
    r"\m(lag(s|gy|ging)?|starved)\M",
    r"|\mslow(s|ing)? (my|the|this|down)\M",
    r"|\m(my|the|this) (machine|computer|laptop|pc|mac)\M.*\m(slow|lag|kill|crash|resource|cpu|mem|disk|dying)",
    r"|\mkill(s|ed|ing)? (my|the|this|all my) ?(machine|computer|laptop|pc|mac|resources)",
    r"|\m(so much|using|eating|chewing|taking|hogging).{0,25}\m(cpu|memory|ram|resources|disk|gb)\M",
    r"|\mout of (memory|disk|ram|space)\M|\mdisk space\M",
    r"|\mchrome (sessions|instances)\M|\mpriorit.{0,25}build",
);

const STATUS: &str = concat!(
    r"^(so|okay|ok|and|right)?[ ,.]*(where are we( now| at)?|status",
    r"|how far (are we|is (it|this))|what.?s happening( now)?|what.?s the status.*",
    r"|any (progress|news|updates?)|progress|update|and|well|so|(so )?what ?now|now what",
    r"|what.?s next)[ ?.!]*$",
);

const GO: &str = concat!(
    r"^((yes|okay|ok|please|then|so|just|well|sure|yeah),? )*",
    r"((do|fix|get|implement) (it|that|this|them|all|both|so)( all)?( done| in| fixed)?",
    r"|go( for it| ahead)?|yes|yep|yeah|sure|proceed|okay|ok|approved)( please| pls| now)?[ .!]*$",
);

const ASKED_FOR_A_GO: &str = r"\?|\mif you\M|\msay (go|the word|yes)\M|go-ahead";

const AGAIN: &str = concat!(
    r"\m(once more|one more time|how many times|as i said",
    r"|(i|we)( have|.ve)? (already|always) (said|told|asked)",
    r"|keep (saying|telling|asking|having to))\M",
    r"|(?<!\mtry )(?<!\mrun it )(?<!\mrun )\magain\M",
);

fn put_to_the_model(words: &str, said_before: Option<&str>) -> String {
    match said_before {
        Some(ending) => format!("{words}\n\n[This answers what a session had just said: {ending}]"),
        None => words.to_owned(),
    }
}

impl crate::store::persistence::eval_repo::EvalDb<'_> {
    pub async fn list_sieved_prompts(
        self,
        since: DateTime<Utc>,
    ) -> Result<Vec<PushbackPrompt>, PersistError> {
        crate::metrics::time_db("list_sieved_prompts", async move {
            let rows = sqlx::query!(
                r#"WITH typed AS (
                       SELECT t.id, t.session_id, t.project_id, t.created_at, s.session_uuid,
                              btrim(regexp_replace(regexp_replace(t.user_prompt,
                                  '^\s*The user sent a new message while you were working:\s*', ''),
                                  '\s*This is how Claude Code surfaces messages the user sends.*$', ''),
                                  E' \t\r\n') AS words
                         FROM memory.operator_turns t
                         JOIN memory.turn_facts f ON f.operator_turn_id = t.id
                         JOIN sessions.sessions s ON s.id = t.session_id
                        WHERE t.created_at >= $1
                          AND t.opened_by = 'operator'
                          AND s.kind = 'interactive'
                          AND f.prompt_kind = 'genuine'
                          AND (t.subject_agent IS NULL OR t.subject_agent = 'main')
                          AND length(t.user_prompt) <= 2000
                          AND t.user_prompt NOT LIKE '%[Image: source:%'
                          AND t.user_prompt NOT LIKE '%[Request interrupted by user]%'
                   ), sieved AS (
                       SELECT typed.*,
                              CASE WHEN length(words) < 400 AND words ~* $2 THEN 'slow_machine'
                                   WHEN words ~* $3 THEN 'status'
                                   WHEN words ~* $4 THEN 'go'
                                   WHEN length(words) BETWEEN 20 AND 1500 AND words ~* $5
                                       THEN 'again' END AS kind
                         FROM typed
                        WHERE words <> '' AND left(words, 1) <> '<'
                   )
                   SELECT sieved.id AS "turn_id!", sieved.session_uuid, sieved.created_at AS "created_at!",
                          COALESCE(p.project_path, '') AS "project_path!",
                          sieved.words AS "words!", sieved.kind AS "kind!",
                          before.ending,
                          COALESCE(c.chunk_embedding::real[], '{}') AS "embedding!"
                     FROM sieved
                     LEFT JOIN projects.projects p ON p.id = sieved.project_id
                     LEFT JOIN LATERAL (
                         SELECT CASE WHEN length(b.final_assistant_text) <= 420
                                     THEN b.final_assistant_text
                                     ELSE '…' || regexp_replace(
                                         right(b.final_assistant_text, 420), '^\S*\s+', '') END AS ending
                           FROM memory.operator_turns b
                          WHERE b.session_id = sieved.session_id
                            AND b.created_at < sieved.created_at
                          ORDER BY b.created_at DESC
                          LIMIT 1) before ON sieved.kind = 'go'
                     LEFT JOIN (memory.operator_turn_chunks c
                                JOIN memory.chunk_roles r ON r.id = c.chunk_role_id AND r.code = 'prompt')
                            ON c.turn_id = sieved.id AND c.chunk_idx = 0
                    WHERE sieved.kind <> 'go' OR before.ending ~* $6"#,
                since,
                SLOW_MACHINE,
                STATUS,
                GO,
                AGAIN,
                ASKED_FOR_A_GO,
            )
            .fetch_all(&self.pool)
            .await?;
            Ok(rows
                .into_iter()
                .filter_map(|r| {
                    Some(PushbackPrompt {
                        turn_id: r.turn_id,
                        session_id: r.session_uuid,
                        at: r.created_at,
                        project_path: r.project_path,
                        asked: put_to_the_model(&r.words, r.ending.as_deref()),
                        text: r.words,
                        embedding: r.embedding,
                        kind: Some(AskKind::of_code(&r.kind)?),
                        said_before: r.ending,
                    })
                })
                .collect())
        })
        .await
    }
}

#[cfg(test)]
#[path = "repeats_sieve_db_tests.rs"]
mod db_tests;
