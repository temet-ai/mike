use chrono::{DateTime, Duration, Utc};
use uuid::Uuid;

use super::{Answers, EARLIER, LATER, Link, Said, TYPED_AHEAD};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::dossier_repo::DossierPersist as _;
use crate::store::persistence::test_support::{TestDb, seed_project, seed_session_turns};

const ONLY_FIRST: &str = "The importer now streams each file in chunks of 64 KB.";
const IN_BOTH: &str = "Every step of the importer ran the whole suite before it went on.";

struct Seeded {
    persist: PersistHandle,
    session: i64,
    turns: Vec<(i64, i64)>,
}

async fn seeded(opened_by: &[&str]) -> anyhow::Result<Option<Seeded>> {
    let Some(server) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    let persist = server.acquire().await?.persist().await?;
    let uuid = Uuid::new_v4();
    let project = seed_project(persist.pool(), &format!("/reply-links/{uuid}")).await?;
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(uuid)
    .bind(project)
    .fetch_one(persist.pool())
    .await?;
    let count = i64::try_from(opened_by.len())?;
    seed_session_turns(persist.pool(), &uuid.to_string(), project, count).await?;
    let opened_by: Vec<String> = opened_by.iter().map(|by| (*by).to_owned()).collect();
    let turns = sqlx::query_as(
        "WITH placed AS (
             SELECT id, start_request_id,
                    row_number() OVER (ORDER BY start_request_id) AS at
               FROM memory.operator_turns WHERE session_id = $1
         ), a_minute_each AS (
             UPDATE requests.requests r
                SET created_at = now() - interval '1 hour' + p.at * interval '1 minute',
                    completed_at = now() - interval '1 hour' + p.at * interval '1 minute'
                                   + interval '20 seconds'
               FROM placed p WHERE r.id = p.start_request_id
         ), told AS (
             UPDATE memory.operator_turns t
                SET opened_by = b.by, user_prompt = 'go on',
                    final_assistant_text = CASE p.at WHEN 1 THEN $3 || E'\\n' || $4
                                                     WHEN 2 THEN $4 ELSE 'The page is done.' END
               FROM placed p JOIN unnest($2::text[]) WITH ORDINALITY AS b(by, at) ON b.at = p.at
              WHERE t.id = p.id
             RETURNING t.id, t.start_request_id)
         SELECT id, start_request_id FROM told ORDER BY start_request_id",
    )
    .bind(session)
    .bind(&opened_by)
    .bind(ONLY_FIRST)
    .bind(IN_BOTH)
    .fetch_all(persist.pool())
    .await?;
    Ok(Some(Seeded {
        persist,
        session,
        turns,
    }))
}

impl Seeded {
    async fn read(&self, message: usize, text: &str) -> anyhow::Result<Link> {
        let message_id = self.turns[message].1;
        let said = Said {
            session_id: self.session,
            message_id,
            text,
        };
        self.persist
            .dossier()
            .read_links(&[said])
            .await?
            .remove(&message_id)
            .ok_or_else(|| anyhow::anyhow!("no link for {text}"))
    }

    async fn says(&self, message: usize, text: &str) -> anyhow::Result<()> {
        sqlx::query("UPDATE memory.operator_turns SET user_prompt = $2 WHERE id = $1")
            .bind(self.turns[message].0)
            .bind(text)
            .execute(self.persist.pool())
            .await?;
        Ok(())
    }

    async fn link_all(&self, at: DateTime<Utc>) -> anyhow::Result<u64> {
        let since = at - Duration::days(1);
        Ok(self
            .persist
            .dossier()
            .link_new_messages(Some(&[self.session]), (since, 100), at)
            .await?)
    }
}

#[tokio::test]
async fn a_message_that_quotes_an_older_answer_is_about_that_turn() -> anyhow::Result<()> {
    let Some(s) = seeded(&["operator"; 4]).await? else {
        return Ok(());
    };
    let of = |turn: usize| Some(s.turns[turn].0);
    for (text, turn, says, candidates) in [
        (
            "that is wrong".to_owned(),
            of(2),
            Some(LATER),
            (of(2), of(1)),
        ),
        (
            format!("> {ONLY_FIRST}\nwhy 64?"),
            of(0),
            Some(EARLIER),
            (of(2), of(0)),
        ),
        (format!("{IN_BOTH}\nreally?"), None, None, (of(1), of(0))),
    ] {
        let link = s.read(3, &text).await?;
        assert_eq!(link.turn_id(), turn, "{text}");
        assert_eq!(link.read_as.as_deref(), says, "{text}");
        assert_eq!((link.later_turn_id, link.earlier_turn_id), candidates);
        assert_eq!(link.is_quoted, turn != of(2));
    }
    Ok(())
}

#[tokio::test]
async fn a_message_that_came_right_after_the_answer_is_left_open() -> anyhow::Result<()> {
    let Some(s) = seeded(&["operator"; 3]).await? else {
        return Ok(());
    };
    assert_eq!(s.read(2, "and tests").await?.open_because, None);
    sqlx::query(
        "UPDATE requests.requests m SET created_at = p.completed_at + interval '1 second'
           FROM requests.requests p WHERE m.id = $1 AND p.id = $2",
    )
    .bind(s.turns[2].1)
    .bind(s.turns[1].1)
    .execute(s.persist.pool())
    .await?;
    let typed_ahead = s.read(2, "and tests").await?;
    assert_eq!(typed_ahead.open_because.as_deref(), Some(TYPED_AHEAD));
    assert_eq!(typed_ahead.turn_id(), Some(s.turns[1].0));
    Ok(())
}

#[tokio::test]
async fn a_message_after_mail_answers_the_turn_a_person_opened() -> anyhow::Result<()> {
    for (opened_by, turn) in [
        (vec!["operator", "machine", "machine", "operator"], 0),
        (vec!["machine", "machine", "machine", "operator"], 2),
    ] {
        let Some(s) = seeded(&opened_by).await? else {
            return Ok(());
        };
        let link = s.read(3, "still wrong").await?;
        assert_eq!(link.turn_id(), Some(s.turns[turn].0), "{opened_by:?}");
    }
    Ok(())
}

#[tokio::test]
async fn a_link_is_written_once_and_only_an_unusual_one_makes_the_facts_due() -> anyhow::Result<()>
{
    let Some(s) = seeded(&["operator"; 4]).await? else {
        return Ok(());
    };
    s.says(3, &format!("> {ONLY_FIRST}\nwhy 64?")).await?;
    let at = Utc::now();
    assert_eq!(s.link_all(at).await?, 3);
    assert_eq!(s.link_all(at).await?, 0);
    let links = s.persist.dossier().links_in_force(&[s.session]).await?;
    assert_eq!(links.len(), 1);
    let link = links[&s.turns[3].1];
    assert_eq!(link.answers, Answers::Turn(s.turns[0].0));
    assert!(!link.is_open);
    let changed: Vec<i64> = sqlx::query_scalar(
        "SELECT message_id FROM memory.reply_links WHERE session_id = $1 AND changed_at IS NOT NULL",
    )
    .bind(s.session)
    .fetch_all(s.persist.pool())
    .await?;
    assert_eq!(changed, [s.turns[3].1]);
    Ok(())
}
