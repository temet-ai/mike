use std::sync::Arc;

use anyhow::{Context, Result, bail};
use chrono::Utc;
use tokio_util::task::TaskTracker;

use super::SecondAnswersArgs;
use crate::config::CliOverrides;
use crate::config::persist_bootstrap::PersistLlmUsageSink;
use crate::decision_labels::on_request::{self, Report, Request, Stopped, Tally};
use crate::decision_labels::second_judge;
use crate::feature_toggles::FeatureToggles;
use crate::llm::{LlmUsageSink, OpenRouterClient};
use crate::mike_state::InForce;
use crate::store::persistence::PersistHandle;

pub(super) async fn second_answers(args: SecondAnswersArgs, cli: CliOverrides) -> Result<()> {
    let persist = super::eval::connect(cli.clone(), args.execute).await?;
    let request = Request::new(args.point, usize::from(args.count), args.from);
    if !args.execute {
        let report = on_request::dry_run(&persist, &request).await?;
        print!("{}", would_ask(&report, &request));
        return Ok(());
    }
    let model = Model::connect(cli, &persist).await?;
    let mut progress = |tally: &Tally| {
        println!(
            "{}: {} of {} stored",
            tally.point, tally.stored, request.each
        );
    };
    let done = on_request::run(&persist, &model.client, &request, &mut progress).await;
    model.flush().await;
    let report = done?;
    print!("{}", asked(&report, &request));
    match report.stopped {
        Some(Stopped::Failing(reason)) => {
            bail!("second-answers stopped, because every call failed for a while: {reason}")
        }
        Some(Stopped::Refused(_)) | None => Ok(()),
    }
}

struct Model {
    client: OpenRouterClient,
    tracker: TaskTracker,
}

impl Model {
    async fn connect(cli: CliOverrides, persist: &PersistHandle) -> Result<Self> {
        let config = crate::config::load::load(cli)
            .context("failed to resolve config for mike second-answers")?;
        let overlay = crate::settings::apply_db_rows_to_overlay(persist.fetch_settings().await?);
        let tracker = TaskTracker::new();
        let sink: Arc<dyn LlmUsageSink> =
            Arc::new(PersistLlmUsageSink::new(persist.clone(), tracker.clone()).await);
        let in_force = InForce::new(FeatureToggles::default(), overlay);
        crate::llm::provider::install(in_force.clone());
        crate::llm::limiter::install_runtime(in_force, Some(sink.clone()));
        let client = second_judge::client(persist, &config.steerer, Some(&sink), Utc::now())
            .await
            .map_err(|reason| anyhow::anyhow!("mike second-answers: {reason}"))?;
        Ok(Self { client, tracker })
    }

    async fn flush(self) {
        self.tracker.close();
        self.tracker.wait().await;
    }
}

fn would_ask(report: &Report, request: &Request) -> String {
    let mut lines = vec![format!(
        "second-answers (dry run): nothing was asked or stored; --execute asks about these calls since {}",
        request.from
    )];
    lines.extend(report.points.iter().map(|tally| {
        format!(
            "{}: {} of {}{}",
            tally.point,
            tally.to_ask,
            request.each,
            short_of(tally.to_ask, request)
        )
    }));
    lines.join("\n") + "\n"
}

fn asked(report: &Report, request: &Request) -> String {
    let mut lines = vec![format!(
        "second-answers (execute): calls since {}",
        request.from
    )];
    let finished = report.stopped.is_none();
    lines.extend(report.points.iter().map(|tally| {
        let short = if finished {
            short_of(tally.stored, request)
        } else {
            ""
        };
        format!(
            "{}: {} of {} stored, {} left undecided, {} failed{short}",
            tally.point, tally.stored, request.each, tally.undecided, tally.failed
        )
    }));
    if let Some(Stopped::Refused(reason)) = &report.stopped {
        lines.push(format!(
            "stopped at the first refusal: {reason}. What was stored is kept; run the command again for the rest"
        ));
    }
    lines.join("\n") + "\n"
}

fn short_of(found: usize, request: &Request) -> &'static str {
    if found < request.each {
        ", which is every call in the window that fits; an earlier --from finds more"
    } else {
        ""
    }
}
