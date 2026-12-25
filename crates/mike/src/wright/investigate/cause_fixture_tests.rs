use std::io::Write as _;

use chrono::Utc;
use serde_json::{Value, json};
use uuid::Uuid;

use super::attended::Attended;
use super::conversation_file::{choose, place};
use super::finish::{Ended, Settled, settle};
use super::home::RunDir;
use super::request::{request_for, root_cause_request_for};
use super::test_support::{Rig, script};
use super::{Claimed, EngineerContext, RunEnd, RunRequest, claim, compare};
use crate::store::persistence::web_repo::{WebDb, WebPersist as _};
use crate::store::persistence::wright::{Pick, RootCausePick};
use crate::wright::{CheckOutcome, CheckRun, Finding};

pub(super) const CHECK: &str = "cause_fixture";
pub(super) const MODEL: &str = "claude-test-1";

pub(super) struct Case {
    pub(super) rig: Rig,
    pub(super) ctx: EngineerContext,
}

pub(super) struct Run {
    pub(super) id: i64,
    pub(super) session: Uuid,
    pub(super) req: RunRequest,
    pub(super) dir: RunDir,
    _attended: Attended,
}

pub(super) fn finding(words: &str) -> Value {
    json!({
        "symptom": format!("{words} symptom"),
        "suspected_cause": format!("{words} suspected"),
        "confirmed_cause": format!("{words} confirmed"),
        "cause_established": true,
        "owning_part": "README.md",
        "kind": "code_defect",
        "remedy": format!("{words} remedy"),
        "evidence": [{"kind": "file", "ref": "README.md"}],
    })
}

pub(super) fn with(mut doc: Value, field: &str, value: Value) -> Value {
    doc[field] = value;
    doc
}

pub(super) fn followup(words: &str, part: &str) -> Value {
    json!([{
        "kind": "hardening",
        "title": format!("{words} title"),
        "body": format!("{words} body"),
        "owning_part": part,
        "same_as": null,
    }])
}

impl Case {
    pub(super) async fn boot() -> anyhow::Result<Self> {
        let rig = Rig::boot(script("true")).await?;
        let mut ctx = rig.ctx.clone();
        ctx.machine.uuid = Some(Uuid::new_v4());
        sqlx::query(
            "INSERT INTO wright.checks (name, source, cadence, expects, probe, query)
             VALUES ($1, 'capture_db', 'regular', 'nothing is slow', 'sql', 'SELECT 1')",
        )
        .bind(CHECK)
        .execute(ctx.persist.pool())
        .await?;
        Ok(Self { rig, ctx })
    }

    pub(super) fn web(&self) -> WebDb<'_> {
        self.ctx.persist.web()
    }

    pub(super) async fn sql(&self, statement: &'static str, id: i64) -> anyhow::Result<()> {
        sqlx::query(statement)
            .bind(id)
            .execute(self.ctx.persist.pool())
            .await?;
        Ok(())
    }

    pub(super) async fn count(&self, query: &'static str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(query)
            .fetch_one(self.ctx.persist.pool())
            .await?)
    }

    pub(super) async fn seen(&self, resources: &[&str]) -> anyhow::Result<()> {
        let outcome = CheckOutcome::Complete(
            resources
                .iter()
                .map(|resource| Finding {
                    scope: "fixture".to_owned(),
                    resource: (*resource).to_owned(),
                    evidence: json!({"seen": resource}),
                })
                .collect(),
        );
        self.web()
            .record_wright_run(&CheckRun {
                check: CHECK,
                source: "capture_db",
                cadence: "regular",
                started_at: Utc::now(),
                outcome: &outcome,
                machine: None,
            })
            .await?;
        self.web().assign_wright_causes().await?;
        Ok(())
    }

    pub(super) async fn problem(&self, resource: &str) -> anyhow::Result<Pick> {
        Ok(sqlx::query_as(
            "SELECT p.id AS problem_id, e.id AS episode_id
               FROM wright.problems p JOIN wright.episodes e ON e.problem_id = p.id
              WHERE p.resource = $1 ORDER BY e.id DESC LIMIT 1",
        )
        .bind(resource)
        .fetch_one(self.ctx.persist.pool())
        .await?)
    }

    pub(super) async fn cause(&self, pick: Pick) -> anyhow::Result<i64> {
        self.web()
            .wright_cause_of(pick.problem_id)
            .await?
            .ok_or_else(|| anyhow::anyhow!("problem {} has no cause", pick.problem_id))
    }

    pub(super) async fn request(&self, pick: Pick) -> anyhow::Result<RunRequest> {
        request_for(&self.ctx.persist, pick)
            .await?
            .ok_or_else(|| anyhow::anyhow!("no request for problem {}", pick.problem_id))
    }

    pub(super) async fn start(&self, pick: Pick) -> anyhow::Result<Run> {
        self.launch(&self.ctx, self.request(pick).await?).await
    }

    pub(super) async fn start_root_cause(
        &self,
        pick: Pick,
        followup_id: i64,
    ) -> anyhow::Result<RunRequest> {
        let root = RootCausePick {
            followup_id,
            problem_id: pick.problem_id,
            episode_id: pick.episode_id,
            check_name: CHECK.to_owned(),
            title: "why".to_owned(),
        };
        root_cause_request_for(&self.ctx.persist, &root)
            .await?
            .ok_or_else(|| anyhow::anyhow!("no root-cause request"))
    }

    pub(super) async fn comparison(&self) -> anyhow::Result<Option<RunRequest>> {
        Ok(compare::next(&self.ctx.persist).await?)
    }

    pub(super) async fn launch(
        &self,
        ctx: &EngineerContext,
        mut req: RunRequest,
    ) -> anyhow::Result<Run> {
        req.resume = choose(ctx, &req).await;
        let session = Uuid::new_v4();
        let Claimed { id, attended, .. } = claim(ctx, &req, session).await?;
        let dir = RunDir::new(&ctx.paths.runs, id);
        dir.create().map_err(anyhow::Error::msg)?;
        place(&dir, req.resume.as_ref()).map_err(anyhow::Error::msg)?;
        Ok(Run {
            id,
            session,
            req,
            dir,
            _attended: attended,
        })
    }

    pub(super) async fn end(
        &self,
        ctx: &EngineerContext,
        run: &Run,
        doc: &Value,
    ) -> anyhow::Result<Settled> {
        let file = run.dir.output.join(run.req.mode.output_file());
        std::fs::write(file, doc.to_string())?;
        let ended = Ended {
            id: run.id,
            session: run.session,
            mode: &run.req.mode,
            dir: &run.dir,
            work: &ctx.paths.slot,
            followup_id: run.req.followup_id,
            resumed_usd: run.req.resume.as_ref().and_then(|resume| resume.total_usd),
        };
        Ok(settle(ctx, &ended, &RunEnd::Exited { code: Some(0) }).await)
    }

    pub(super) async fn accept(&self, pick: Pick, doc: &Value) -> anyhow::Result<i64> {
        let run = self.start(pick).await?;
        run.claude_says("looked", 0.5)?;
        let settled = self.end(&self.ctx, &run, doc).await?;
        settled
            .finding_id
            .ok_or_else(|| anyhow::anyhow!("not accepted: {:?}", settled.output))
    }

    pub(super) async fn done(self) -> anyhow::Result<()> {
        self.rig.cleanup().await
    }
}

impl Run {
    pub(super) fn conversation(&self) -> std::path::PathBuf {
        self.dir
            .projects
            .join("-work")
            .join(format!("{}.jsonl", self.session))
    }

    pub(super) fn claude_says(&self, words: &str, total_usd: f64) -> anyhow::Result<()> {
        let path = self.conversation();
        std::fs::create_dir_all(path.parent().unwrap_or(&path))?;
        let earlier = match &self.req.resume {
            Some(resume) => {
                std::fs::read_to_string(path.with_file_name(format!("{}.jsonl", resume.session)))?
            }
            None => String::new(),
        };
        let line = json!({
            "type": "assistant",
            "timestamp": Utc::now(),
            "message": {
                "model": MODEL,
                "content": words,
                "usage": {"input_tokens": 10, "cache_read_input_tokens": 900,
                          "cache_creation_input_tokens": 80, "output_tokens": 10},
            },
        });
        let mut file = std::fs::File::create(&path)?;
        write!(file, "{earlier}{line}\n{{\"type\":\"summary\"}}\n")?;
        std::fs::write(
            &self.dir.stdout,
            json!({"type": "result", "total_cost_usd": total_usd}).to_string(),
        )?;
        Ok(())
    }

    pub(super) fn text(&self) -> String {
        text_of(&self.req)
    }
}

pub(super) fn text_of(req: &RunRequest) -> String {
    let mut text = req.brief.clone();
    for (name, value) in &req.inputs {
        text.push_str(&format!("\n== {name}\n{value:#}"));
    }
    text
}

pub(super) fn input<'a>(req: &'a RunRequest, name: &str) -> anyhow::Result<&'a Value> {
    req.inputs
        .iter()
        .find(|(file, _)| file == name)
        .map(|(_, value)| value)
        .ok_or_else(|| anyhow::anyhow!("the request has no {name}"))
}
