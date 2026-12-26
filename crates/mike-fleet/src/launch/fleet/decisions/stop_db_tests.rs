use serde_json::{Value, json};
use uuid::Uuid;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::super::stop_facts::gather;
use super::super::test_support::DecisionsFixture;
use super::*;
use crate::feature_toggles::FeatureToggles;
use crate::launch::fleet::check::{CheckRequest, asker, flight_tests};
use crate::launch::fleet::check_run::requested;
use crate::launch::fleet::definition::FleetDefinition;
use crate::launch::fleet::seated::Seated;
use crate::launch::fleet::watch::git;
use crate::llm::OpenRouterClient;
use crate::mike_state::InForce;
use crate::settings::SettingsOverlay;
use crate::store::persistence::fleet::NewTreeChange;
use crate::store::persistence::fleet::tests::seed::{seed_request, seed_response, usage};
use crate::store::persistence::fleet_repo::FleetPersist as _;
use crate::store::persistence::launch_repo::LaunchPersist as _;

fn answers(claims: f64, waiting: f64, unanswered: f64) -> Value {
    let noul = |value: f64| json!({"type": "noul", "noul": value});
    json!({
        "model": "typesafe/jev-1.14",
        "answers": {
            "final_message_claims_done": noul(claims),
            "waiting_on_something_running": noul(waiting),
            "question_to_coordinator_unanswered": noul(unanswered),
        },
        "usage": {"input_tokens": 10, "output_tokens": 1, "cost": 0.00001}
    })
}

pub(super) async fn stub(status: u16, body: Value) -> MockServer {
    let server = MockServer::start().await;
    Mock::given(method("POST"))
        .and(path("/alpha/decisions"))
        .respond_with(ResponseTemplate::new(status).set_body_json(body))
        .mount(&server)
        .await;
    server
}

pub(super) fn layer(
    server: &MockServer,
    fx: &DecisionsFixture,
    on: bool,
) -> anyhow::Result<(FleetDecisions, InForce)> {
    let client = OpenRouterClient::new(
        "sk-test".to_owned(),
        "typesafe/jev-1.14".to_owned(),
        Some(server.uri()),
        None,
    )?;
    let toggles = InForce::new(
        FeatureToggles {
            decisions: on,
            ..FeatureToggles::default()
        },
        SettingsOverlay::default(),
    );
    let decisions = FleetDecisions::new(client, fx.handle.clone(), toggles.clone());
    Ok((decisions, toggles))
}

pub(super) fn facts(uncommitted: usize) -> StopFacts {
    StopFacts {
        seat: "worker-T1".into(),
        task: "T1".into(),
        uncommitted: (0..uncommitted).map(|i| format!("src/f{i}.rs")).collect(),
        last_change_at: None,
        check_passed_after_change: false,
        last_check: None,
        open_asks: Vec::new(),
        check_running: false,
        own_check_running: false,
        own_command_running: None,
        done_when: None,
        last_commit_sha: None,
        last_commit_at: None,
        last_report_at: None,
        report_filed_awaiting_verdict: false,
        last_report_refusal: None,
    }
}

pub(super) fn said_done() -> StopRequest {
    StopRequest {
        final_message: Some("T1 is finished and reported.".into()),
        ..StopRequest::default()
    }
}

pub(super) async fn decide(
    decisions: &FleetDecisions,
    mode: Mode,
    (facts, request): (StopFacts, StopRequest),
    fx: &DecisionsFixture,
) -> Decision {
    answer(
        Some(decisions),
        mode,
        (facts, request),
        (fx.worker, fx.fleet_id),
    )
    .await
    .decision
}

#[tokio::test]
async fn answer_a_done_claim_with_nothing_uncommitted_lets_the_stop_through() -> anyhow::Result<()>
{
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let server = stub(200, answers(0.95, 0.05, 0.05)).await;
    let (decisions, _) = layer(&server, &fx, true)?;
    let got = decide(&decisions, Mode::On, (facts(0), said_done()), &fx).await;
    assert_eq!(got, Decision::LetThrough);
    fx.finish().await
}

#[tokio::test]
async fn answer_flipping_the_toggle_changes_the_next_stop_with_no_restart() -> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let server = stub(200, answers(0.05, 0.05, 0.05)).await;
    let (decisions, toggles) = layer(&server, &fx, true)?;
    assert_eq!(
        decide(&decisions, Mode::On, (facts(0), said_done()), &fx).await,
        Decision::PushBack
    );
    toggles.set_toggles(FeatureToggles {
        decisions: false,
        ..FeatureToggles::default()
    });
    assert_eq!(
        decide(&decisions, Mode::On, (facts(0), said_done()), &fx).await,
        Decision::Off
    );
    toggles.set_toggles(FeatureToggles {
        decisions: true,
        ..FeatureToggles::default()
    });
    assert_eq!(
        decide(&decisions, Mode::On, (facts(0), said_done()), &fx).await,
        Decision::PushBack
    );
    fx.finish().await
}

#[tokio::test]
async fn answer_uncommitted_unchecked_changes_are_pushed_back_even_when_the_client_fails()
-> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let server = stub(500, json!({})).await;
    let (decisions, _) = layer(&server, &fx, true)?;
    let got = decide(&decisions, Mode::On, (facts(3), said_done()), &fx).await;
    assert_eq!(got, Decision::PushBack);
    assert!(
        server
            .received_requests()
            .await
            .unwrap_or_default()
            .is_empty()
    );
    fx.finish().await
}

#[tokio::test]
async fn answer_shadow_and_off_modes_do_not_decide() -> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let server = stub(200, answers(0.05, 0.05, 0.05)).await;
    let (decisions, _) = layer(&server, &fx, true)?;
    for mode in [Mode::Shadow, Mode::Off] {
        let got = decide(&decisions, mode, (facts(3), said_done()), &fx).await;
        assert_eq!(got, Decision::Off, "{mode:?}");
    }
    let _ = Uuid::nil();
    fx.finish().await
}

#[tokio::test]
async fn fleet_stop_check_skips_ended_seat() -> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    let server = stub(200, answers(0.05, 0.05, 0.05)).await;
    let (decisions, _) = layer(&server, &fx, true)?;
    assert_eq!(
        decide(&decisions, Mode::On, (facts(0), said_done()), &fx).await,
        Decision::PushBack
    );
    let asked_before = server.received_requests().await.unwrap_or_default().len();
    assert_eq!(asked_before, 1);

    sqlx::query(
        "UPDATE sessions.sessions
            SET last_seen = now() - interval '2 hours', ended_at = now() - interval '1 hour',
                ended_reason = 'released'
          WHERE session_uuid = $1",
    )
    .bind(fx.worker)
    .execute(fx.handle.pool())
    .await?;
    crate::session_state::actors::calls::clear();

    assert_eq!(
        decide(&decisions, Mode::On, (facts(0), said_done()), &fx).await,
        Decision::Off
    );
    let asked_after = server.received_requests().await.unwrap_or_default().len();
    assert_eq!(asked_after, asked_before);
    fx.finish().await
}

const OWN_COMMAND: &str = "scripts/cx nextest run -p parser";
const PEER_COMMAND: &str = "scripts/sb-test docs";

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

    pub async fn launches(
        &self,
        id: &str,
        command: &str,
        (at, output): (DateTime<Utc>, Option<&str>),
    ) -> anyhow::Result<()> {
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

    async fn stored(&self, session: Uuid, ledger: &str, command: &str) -> anyhow::Result<i64> {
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

    async fn stops(&self) -> anyhow::Result<StopAnswer> {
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

fn let_through(got: &StopAnswer) -> bool {
    got.decision == Decision::LetThrough
}

#[tokio::test]
async fn stop_a_seat_waiting_for_its_own_check_is_never_sent_back() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.edit().await?;
    let unchecked = seat.stops().await?;
    assert_eq!(unchecked.decision, Decision::PushBack, "{unchecked:?}");
    seat.asks(seat.fx.peer, PEER_COMMAND).await?;
    let only_a_peer = seat.stops().await?;
    assert_eq!(only_a_peer.decision, Decision::PushBack, "{only_a_peer:?}");

    let own = seat.asks(seat.fx.worker, OWN_COMMAND).await?;
    let queued = seat.stops().await?;
    assert!(let_through(&queued), "queued: {queued:?}");

    seat.fx
        .handle
        .fleet()
        .mark_tree_check_executing(own)
        .await?;
    let running = seat.stops().await?;
    assert!(let_through(&running), "running: {running:?}");
    flight_tests::land(own);
    let cut_off = seat.stops().await?;
    assert_eq!(
        cut_off.decision,
        Decision::PushBack,
        "mike restarted, so no result arrives: {cut_off:?}"
    );

    seat.ends(own, 0).await?;
    let theirs = seat
        .stored(seat.fx.peer, &seat.fx.run, PEER_COMMAND)
        .await?;
    seat.ends(theirs, 1).await?;
    let passed = seat.stops().await?;
    assert!(let_through(&passed), "passed: {passed:?}");
    assert!(!seat.jev_was_asked().await);

    seat.edit().await?;
    let changed_since = seat.stops().await?;
    assert_eq!(
        changed_since.decision,
        Decision::PushBack,
        "{changed_since:?}"
    );
    seat.fx.finish().await
}

#[tokio::test]
async fn stop_with_everything_committed_waits_for_the_seats_own_check_only() -> anyhow::Result<()> {
    let Some(seat) = WaitingSeat::boot().await? else {
        return Ok(());
    };
    seat.asks(seat.fx.peer, PEER_COMMAND).await?;
    let own = seat.asks(seat.fx.worker, OWN_COMMAND).await?;
    let waiting = seat.stops().await?;
    assert!(let_through(&waiting), "{waiting:?}");
    assert!(!seat.jev_was_asked().await);

    seat.ends(own, 0).await?;
    let idle = seat.stops().await?;
    assert_eq!(idle.decision, Decision::PushBack, "{idle:?}");
    assert!(seat.jev_was_asked().await);
    seat.fx.finish().await
}
