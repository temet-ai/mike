use chrono::Duration;
use mike::config::subcommands::dossier_backfill::{BackfillOptions, BackfillStage, run_backfill};
use mike::store::persistence::prompt_classification::ClassificationWrite;

use super::{
    Fixture, NewRequest, fixture, insert_request, insert_session, insert_turn,
    stored_classification,
};

const TYPED_INTO: &str = "claude-cli/2.1.400 (external, cli)";
const PRINT_RUN: &str = "claude-cli/2.1.400 (external, sdk-cli)";

struct Past<'a> {
    request_id: i64,
    session_id: i64,
    user_agent: &'a str,
    text: &'a str,
    opened_by: &'a str,
    in_loop: bool,
    labelled: bool,
}

impl<'a> Past<'a> {
    fn typed(session_id: i64, request_id: i64, text: &'a str) -> Self {
        Self {
            request_id,
            session_id,
            user_agent: TYPED_INTO,
            text,
            opened_by: "operator",
            in_loop: false,
            labelled: true,
        }
    }

    async fn store(&self, f: &Fixture) -> anyhow::Result<()> {
        let at = f.base + Duration::seconds(self.request_id - 9000);
        insert_request(
            f.handle.pool(),
            &NewRequest {
                id: self.request_id,
                session_id: self.session_id,
                project_id: f.project_id,
                at,
                human_prompt: self.text,
                author: "operator",
                agent_id: None,
            },
        )
        .await?;
        sqlx::query(
            "UPDATE requests.requests r
                SET request_headers = jsonb_build_array(jsonb_build_array('user-agent', $2::text)),
                    turn_type_id = tt.id
               FROM requests.turn_types tt
              WHERE r.id = $1 AND tt.code = $3",
        )
        .bind(self.request_id)
        .bind(self.user_agent)
        .bind(if self.in_loop {
            "tool_loop"
        } else {
            "user_prompt"
        })
        .execute(f.handle.pool())
        .await?;
        insert_turn(
            f,
            self.session_id,
            self.request_id,
            Some(self.opened_by),
            at,
        )
        .await?;
        if self.labelled {
            f.handle
                .write_classification_row(&ClassificationWrite {
                    request_id: self.request_id,
                    session_db_id: self.session_id,
                    kind_code: "operator",
                    rule: None,
                    repeat_key: None,
                    classifier_version: "genuine-v3",
                })
                .await?;
        }
        Ok(())
    }
}

async fn openers(f: &Fixture) -> anyhow::Result<Vec<(i64, String)>> {
    Ok(sqlx::query_as(
        "SELECT start_request_id, opened_by FROM memory.operator_turns ORDER BY start_request_id",
    )
    .fetch_all(f.handle.pool())
    .await?)
}

async fn kind_of(f: &Fixture, request_id: i64) -> anyhow::Result<Option<String>> {
    Ok(stored_classification(f.handle.pool(), request_id)
        .await?
        .map(|row| row.0))
}

fn backfill(f: &Fixture, execute: bool) -> BackfillOptions {
    BackfillOptions {
        from: f.base - Duration::days(1),
        until: None,
        stage: BackfillStage::All,
        batch_sessions: 50,
        execute,
    }
}

async fn seed_history(f: &Fixture) -> anyhow::Result<()> {
    let print = f.session_id;
    let stage = insert_session(f.handle.pool(), f.project_id, f.base).await?;
    let past = [
        Past {
            user_agent: PRINT_RUN,
            ..Past::typed(print, 9001, "list the files that changed today")
        },
        Past::typed(
            stage,
            9010,
            "TemeT: the review found two problems, fix them",
        ),
        Past::typed(stage, 9011, "no, keep the old name for that column"),
        Past {
            in_loop: true,
            labelled: false,
            ..Past::typed(stage, 9012, "TemeT: CI check rust failed")
        },
        Past {
            in_loop: true,
            labelled: false,
            ..Past::typed(stage, 9013, "stop, that is the wrong file")
        },
        Past {
            opened_by: "agent",
            ..Past::typed(stage, 9014, "TemeT: a prompt an agent opened a turn with")
        },
        Past {
            in_loop: true,
            ..Past::typed(
                stage,
                9015,
                "From session b8e75c9b: push now, without waiting",
            )
        },
    ];
    for prompt in &past {
        prompt.store(f).await?;
    }
    Ok(())
}

fn expected(rows: &[(i64, &str)]) -> Vec<(i64, String)> {
    rows.iter()
        .map(|(id, opened_by)| (*id, (*opened_by).to_owned()))
        .collect()
}

#[tokio::test]
async fn dossier_backfill_moves_program_prompts_off_the_operator() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    seed_history(&f).await?;
    let before = openers(&f).await?;

    let dry = run_backfill(&f.handle, &backfill(&f, false), |_| {}).await?;
    assert_eq!(dry.opened_by_filled, 4, "dry run: {dry:?}");
    assert_eq!(openers(&f).await?, before, "a dry run writes nothing");

    let done = run_backfill(&f.handle, &backfill(&f, true), |_| {}).await?;
    assert_eq!(done.opened_by_filled, 4, "backfill: {done:?}");
    assert_eq!(
        openers(&f).await?,
        expected(&[
            (9001, "launcher"),
            (9010, "launcher"),
            (9011, "operator"),
            (9012, "launcher"),
            (9013, "operator"),
            (9014, "agent"),
            (9015, "machine"),
        ])
    );
    assert_eq!(kind_of(&f, 9001).await?.as_deref(), Some("launcher-prompt"));
    assert_eq!(kind_of(&f, 9010).await?.as_deref(), Some("launcher-prompt"));
    assert_eq!(kind_of(&f, 9011).await?.as_deref(), Some("operator"));
    assert_eq!(kind_of(&f, 9012).await?.as_deref(), Some("launcher-prompt"));
    assert_eq!(kind_of(&f, 9013).await?.as_deref(), Some("operator"));
    assert_eq!(
        kind_of(&f, 9015).await?.as_deref(),
        Some("teammate-message")
    );

    let again = run_backfill(&f.handle, &backfill(&f, true), |_| {}).await?;
    assert_eq!((again.classified, again.opened_by_filled), (0, 0));
    f.db.cleanup().await?;
    Ok(())
}
