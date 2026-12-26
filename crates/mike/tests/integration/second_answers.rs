use std::os::unix::fs::PermissionsExt as _;
use std::path::PathBuf;
use std::process::Output;

use mike::store::persistence::PersistHandle;
use mike::store::test_support::{self, TestDbHandle};
use serde_json::{Value, json};

struct Program {
    db: TestDbHandle,
    persist: PersistHandle,
    home: tempfile::TempDir,
}

impl Program {
    async fn with_calls(count: i32) -> anyhow::Result<Option<Self>> {
        let Some(db) = test_support::acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let persist = db.persist().await?;
        sqlx::query(
            "INSERT INTO decisions.records
                 (point, mode, question_set, question_set_hash, model_requested, state, questions,
                  request_body, outcome, answers, applied)
             SELECT 'prod_detect', 'on', 'test_v1', 'h', 'typesafe/jev-1.14',
                    jsonb_build_object('message', n),
                    '{\"only_nudge\": {\"type\": \"noul\", \"instructions\": \"\",
                                       \"criteria\": {\"true\": \"\", \"false\": \"\"}}}',
                    '{}', 'ok', '{\"only_nudge\": {\"type\": \"noul\", \"noul\": 0.9}}', 'sent'
               FROM generate_series(1, $1) AS n",
        )
        .bind(count)
        .execute(persist.pool())
        .await?;
        let program = Self {
            db,
            persist,
            home: tempfile::tempdir()?,
        };
        program.judge_with("claude/sonnet").await?;
        Ok(Some(program))
    }

    async fn judge_with(&self, model: &str) -> anyhow::Result<()> {
        self.persist
            .upsert_setting("judge_lessons.model", &json!(model))
            .await?;
        Ok(())
    }

    fn claude(&self) -> PathBuf {
        self.home.path().join("claude")
    }

    fn claude_says(&self, result: &Value) -> anyhow::Result<()> {
        std::fs::write(
            self.claude(),
            format!("#!/bin/sh\ncat > /dev/null\ncat <<'END'\n{result}\nEND\n"),
        )?;
        std::fs::set_permissions(self.claude(), std::fs::Permissions::from_mode(0o700))?;
        Ok(())
    }

    async fn second_answers(&self, args: &[&str]) -> anyhow::Result<(Output, String)> {
        let home = self.home.path();
        let output = tokio::process::Command::new(crate::mike_program::mike_program()?)
            .args(["second-answers", "--point", "prod_detect"])
            .args(args)
            .env_clear()
            .env("HOME", home)
            .env("PATH", "/usr/bin:/bin")
            .env("XDG_CONFIG_HOME", home.join("config"))
            .env("XDG_STATE_HOME", home.join("state"))
            .env("MIKE_DATABASE_URL", &self.db.database_url)
            .env("MIKE_CLAUDE_CLI_BIN", self.claude())
            .current_dir(home)
            .output()
            .await?;
        let printed = [output.stdout.clone(), output.stderr.clone()].concat();
        Ok((output, String::from_utf8_lossy(&printed).into_owned()))
    }

    async fn stored(&self) -> anyhow::Result<(i64, i64)> {
        Ok(sqlx::query_as(
            "SELECT count(*) FILTER (WHERE writer = 'claude' AND label = 'right'
                                       AND evidence ->> 'model' = 'claude/sonnet'), count(*)
               FROM decisions.outcomes WHERE label_source = 'second_answer'",
        )
        .fetch_one(self.persist.pool())
        .await?)
    }
}

#[tokio::test]
async fn second_answers_prints_a_dry_run_stores_on_execute_and_stops_at_a_usage_limit()
-> anyhow::Result<()> {
    let Some(program) = Program::with_calls(6).await? else {
        return Ok(());
    };
    program.claude_says(&json!({
        "type": "result", "subtype": "success", "is_error": false, "session_id": "s",
        "structured_output": {"only_nudge": true},
    }))?;

    let (dry, said) = program.second_answers(&["--count", "4"]).await?;
    assert!(dry.status.success(), "{said}");
    assert!(said.contains("prod_detect: 4 of 4\n"), "{said}");
    assert_eq!(program.stored().await?, (0, 0));

    let (done, said) = program
        .second_answers(&["--count", "4", "--execute"])
        .await?;
    assert!(done.status.success(), "{said}");
    let summary = "prod_detect: 4 of 4 stored, 0 left undecided, 0 failed\n";
    assert!(said.contains(summary), "{said}");
    assert_eq!(program.stored().await?, (4, 4));

    program.claude_says(&json!({
        "type": "result", "is_error": true, "api_error_status": 429,
        "result": "You've hit your weekly limit",
    }))?;
    let (limited, said) = program
        .second_answers(&["--count", "2", "--execute"])
        .await?;
    assert!(limited.status.success(), "{said}");
    let stopped = "stopped at the first refusal: Claude usage limit reached";
    assert!(said.contains(stopped), "{said}");

    program.judge_with("google/gemini-3.5-flash-lite").await?;
    let (refused, said) = program
        .second_answers(&["--count", "2", "--execute"])
        .await?;
    assert!(!refused.status.success(), "{said}");
    assert!(said.contains("judge_lessons.model is google/"), "{said}");
    assert_eq!(program.stored().await?, (4, 4));
    program.db.cleanup().await
}
