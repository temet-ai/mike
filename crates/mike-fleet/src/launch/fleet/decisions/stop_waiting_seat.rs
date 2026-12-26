use serde_json::json;
use uuid::Uuid;
use wiremock::MockServer;

use super::super::stop_facts::gather;
use super::super::test_support::DecisionsFixture;
use super::db_tests::{answers, layer, stub};
use super::*;
use crate::launch::fleet::check::{CheckRequest, asker, flight_tests};
use crate::launch::fleet::check_run::requested;
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::seated::Seated;
use crate::launch::fleet::watch::git;
use crate::store::persistence::fleet::NewTreeChange;
use crate::store::persistence::fleet::tests::seed::{seed_request, seed_response, usage};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;

pub struct WaitingSeat {
    pub fx: DecisionsFixture,
    checkout: tempfile::TempDir,
    pub def: FleetDefinition,
    decisions: FleetDecisions,
    jev: MockServer,
}

impl WaitingSeat {
    pub async fn boot() -> anyhow::Result<Option<Self>> {
        let checkout = tempfile::tempdir()?;
        let repo = checkout.path().to_string_lossy().into_owned();
        std::fs::create_dir_all(checkout.path().join("src/parser"))?;
        std::fs::write(checkout.path().join("src/parser/a.rs"), "one\n")?;
        for args in [
            vec!["init", "-q", "-b", "main"],
            vec!["config", "user.email", "t@example.com"],
            vec!["config", "user.name", "t"],
            vec!["add", "."],
            vec!["commit", "-q", "-m", "base"],
        ] {
            git(&repo, &args, None)
                .await
                .ok_or_else(|| anyhow::anyhow!("git {args:?}"))?;
        }
        let extra = json!({"repo": repo, "branch": "main"});
        let Some(fx) = DecisionsFixture::boot(extra).await? else {
            return Ok(None);
        };
        let row = fx
            .handle
            .fleet()
            .find_fleet(&fx.run)
            .await?
            .ok_or_else(|| anyhow::anyhow!("the fixture's fleet is not stored"))?;
        let def = FleetDefinition::from_value(&row.definition).map_err(anyhow::Error::msg)?;
        let jev = stub(200, answers(0.05, 0.05, 0.05)).await;
        let (decisions, _) = layer(&jev, &fx, true)?;
        Ok(Some(Self {
            fx,
            checkout,
            def,
            decisions,
            jev,
        }))
    }

    pub async fn edit(&self) -> anyhow::Result<()> {
        std::fs::write(
            self.checkout.path().join("src/parser/a.rs"),
            Uuid::new_v4().to_string(),
        )?;
        self.fx
            .handle
            .fleet()
            .insert_tree_changes(
                &self.fx.run,
                &[NewTreeChange {
                    path: "src/parser/a.rs".into(),
                    change: "modified".into(),
                    content_sha: None,
                }],
            )
            .await?;
        Ok(())
    }

    pub(super) async fn steps(&self, at: DateTime<Utc>) -> anyhow::Result<(i64, i64)> {
        let (session, project) = self
            .fx
            .handle
            .launch()
            .resolve_session_core(self.fx.worker)
            .await?
            .ok_or_else(|| anyhow::anyhow!("the worker session was not seeded"))?;
        let pool = self.fx.handle.pool();
        let request = seed_request(pool, session, project, None, at).await?;
        seed_response(pool, request, &usage(1, 0, 0)).await?;
        Ok((session, request))
    }

    pub(in crate::launch::fleet) async fn starts_agent(
        &self,
        id: &str,
        owner: Option<&str>,
        at: DateTime<Utc>,
    ) -> anyhow::Result<()> {
        let (session, request) = self.steps(at).await?;
        sqlx::query(
            "INSERT INTO agents.work_items
                 (session_id, wire_tool_use_id, kind, task_id, owner_agent_id, description,
                  launched_request_id, launched_at)
             VALUES ($1, $2, 'agent', $3, $4, 'Review the parser', $5, $6)",
        )
        .bind(session)
        .bind(format!("toolu_{}", Uuid::new_v4()))
        .bind(id)
        .bind(owner)
        .bind(request)
        .bind(at)
        .execute(self.fx.handle.pool())
        .await?;
        Ok(())
    }

    pub(super) async fn asks_agent_again(&self, id: &str, at: DateTime<Utc>) -> anyhow::Result<()> {
        let (session, request) = self.steps(at).await?;
        sqlx::query(
            "INSERT INTO tools.uses (wire_tool_use_id, request_id, session_id, ord, tool_name, input, created_at)
             VALUES ($1, $2, $3, 0, 'SendMessage', jsonb_build_object('to', $4::text), $5)",
        )
        .bind(format!("toolu_{}", Uuid::new_v4()))
        .bind(request)
        .bind(session)
        .bind(id)
        .bind(at)
        .execute(self.fx.handle.pool())
        .await?;
        Ok(())
    }

    pub(super) fn owes_a_report(&mut self) {
        if let Some(task) = self.def.tasks.get_mut("T1") {
            task.criteria = vec!["C1".into()];
        }
    }

    pub async fn launches(
        &self,
        id: &str,
        command: &str,
        (at, output): (DateTime<Utc>, Option<&str>),
    ) -> anyhow::Result<()> {
        let (session, request) = self.steps(at).await?;
        let pool = self.fx.handle.pool();
        let wire = format!("toolu_{}", Uuid::new_v4());
        sqlx::query(
            "INSERT INTO tools.uses (wire_tool_use_id, request_id, session_id, ord, tool_name, input, created_at)
             VALUES ($1, $2, $3, 0, 'Bash', jsonb_build_object('command', $4::text), $5)",
        )
        .bind(&wire)
        .bind(request)
        .bind(session)
        .bind(command)
        .bind(at)
        .execute(pool)
        .await?;
        sqlx::query(
            "INSERT INTO agents.work_items
                 (session_id, wire_tool_use_id, kind, task_id, launched_request_id, launched_at, output_path)
             VALUES ($1, $2, 'bash', $3, $4, $5, $6)",
        )
        .bind(session)
        .bind(&wire)
        .bind(id)
        .bind(request)
        .bind(at)
        .bind(output)
        .execute(pool)
        .await?;
        Ok(())
    }

    pub async fn asks(&self, session: Uuid, command: &str) -> anyhow::Result<i64> {
        let request = CheckRequest {
            session,
            wait_seconds: None,
            status: false,
            test: None,
            command: Some(command.to_owned()),
            commit: None,
            ruling: None,
            withdraw: None,
        };
        let ledger = requested(&self.def, &self.fx.run, &request)
            .map_err(anyhow::Error::msg)?
            .ok_or_else(|| anyhow::anyhow!("a command has a ledger of its own"))?
            .ledger;
        let receipt = self.stored(session, &ledger, command).await?;
        flight_tests::take_off(&ledger, receipt);
        Ok(receipt)
    }

    pub(super) async fn stored(
        &self,
        session: Uuid,
        ledger: &str,
        command: &str,
    ) -> anyhow::Result<i64> {
        let seated = Seated::of_run(&self.fx.handle, &self.fx.run, &self.def).await;
        let who = asker(&self.def, &seated, session)
            .ok_or_else(|| anyhow::anyhow!("the session holds no seat"))?;
        Ok(self
            .fx
            .handle
            .fleet()
            .begin_tree_check(ledger, "state", command, &who.seat)
            .await?)
    }

    pub async fn ends(&self, receipt: i64, exit: i32) -> anyhow::Result<()> {
        flight_tests::land(receipt);
        self.fx
            .handle
            .fleet()
            .finish_tree_check(receipt, Some(exit), "", Some("state"))
            .await?;
        Ok(())
    }

    pub(super) async fn stops(&self) -> anyhow::Result<StopAnswer> {
        self.stops_with(StopRequest::default()).await
    }

    pub async fn finish(self) -> anyhow::Result<()> {
        self.fx.finish().await
    }

    pub(super) async fn stops_with(&self, request: StopRequest) -> anyhow::Result<StopAnswer> {
        let seated = Seated::of_run(&self.fx.handle, &self.fx.run, &self.def).await;
        let facts = gather(
            &self.fx.handle,
            (&self.def, &seated),
            &self.fx.run,
            self.fx.worker,
        )
        .await
        .ok_or_else(|| anyhow::anyhow!("the worker holds a task"))?;
        Ok(answer(
            Some(&self.decisions),
            Mode::On,
            (facts, request),
            (self.fx.worker, self.fx.fleet_id),
        )
        .await)
    }

    pub(super) async fn jev_was_asked(&self) -> bool {
        !self
            .jev
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    }
}
