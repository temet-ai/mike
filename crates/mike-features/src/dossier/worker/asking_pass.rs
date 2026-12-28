use chrono::Utc;

use super::BuilderLoop;
use crate::dossier::ask_again;
use crate::dossier::asking::Asking;
use crate::llm::decisions::env::DecisionEnv;
use crate::steerer::fleet::interjection_backfill::Tally;
use crate::store::persistence::PersistError;
use crate::worker_state::{DueReason, Ran, Skip};

impl BuilderLoop {
    pub(super) async fn ask_again(&mut self) {
        let Some(env) = self.decisions() else {
            let on = self.deps.toggles.toggles().decisions;
            let why = if on { Skip::NoClient } else { Skip::ToggleOff };
            self.asking_record.skipped(why);
            return;
        };
        let admitted = self
            .deps
            .persist
            .worker_role_admission(&ask_again::ROLE, ask_again::EVERY)
            .await;
        if let Err(refusal) = admitted {
            self.asking_record.refused(refusal);
            return;
        }
        self.asking_record.started();
        match self.ask_for_what_is_open(&env).await {
            Ok(asking) => self.heard(asking).await,
            Err(e) => {
                tracing::warn!(error = %e, "dossier builder: asking again failed");
                let ran = Ran::scheduled(false, DueReason::Scheduled);
                self.asking_record.failed(&e.to_string(), ran).await;
            }
        }
    }

    async fn heard(&self, asking: Asking) {
        if asking == Asking::Nobody {
            self.deps
                .persist
                .give_role_back_unanswered(&ask_again::ROLE)
                .await;
        }
        let ran = Ran::scheduled(asking != Asking::Answered, DueReason::Scheduled);
        self.asking_record.ran(ran).await;
    }

    async fn ask_for_what_is_open(&mut self, env: &DecisionEnv) -> Result<Asking, PersistError> {
        let now = Utc::now();
        let kinds = ask_again::interjection_kinds(env, now).await?;
        log_kinds(kinds);
        let heard = match kinds {
            Tally {
                classified: 1.., ..
            } => Asking::Answered,
            Tally {
                nobody_answers: true,
                found: 1,
                ..
            } => Asking::Nobody,
            Tally {
                nobody_answers: true,
                ..
            } => Asking::Stopped,
            _ => Asking::Unheard,
        };
        if kinds.nobody_answers || !self.enabled() {
            return Ok(heard);
        }
        let sessions = ask_again::undecided_sessions(env, self.runtime.lookback, now).await?;
        let built = self.build_while_somebody_answers(&sessions).await;
        Ok(if heard == Asking::Answered {
            heard
        } else {
            built
        })
    }

    async fn build_while_somebody_answers(&mut self, sessions: &[i64]) -> Asking {
        let mut answered = false;
        let mut rest = sessions;
        while !rest.is_empty() {
            let size = if answered { self.batch_size() } else { 1 };
            let (now, later) = rest.split_at(size.min(rest.len()));
            match self.build(now).await {
                Asking::Nobody | Asking::Stopped if answered => return Asking::Answered,
                ended @ (Asking::Nobody | Asking::Stopped) => return ended,
                Asking::Answered => answered = true,
                Asking::Unheard => {}
            }
            rest = later;
        }
        if answered {
            Asking::Answered
        } else {
            Asking::Unheard
        }
    }
}

fn log_kinds(tally: Tally) {
    if tally.found > 0 || tally.held > 0 {
        tracing::info!(
            asked = tally.found,
            filled = tally.classified,
            too_long_and_unchanged = tally.held,
            "dossier builder: asked again for the kind of interjections"
        );
    }
}
