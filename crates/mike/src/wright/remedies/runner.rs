use crate::store::persistence::web_repo::WebPersist as _;
use serde_json::Value;

use super::{
    Action, Halt, Owners, PAUSE_AFTER_REFUSALS, TURN_OFF_AFTER_INEFFECTIVE, dispatch, fleet,
};
use crate::store::persistence::PersistError;
use crate::store::persistence::wright::remedies::{Claim, Measured, PendingAction};

const BATCH: i64 = 50;
pub(crate) const RESUME_AFTER_SECS: f64 = 120.0;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Settled {
    Verified,
    Refused { paused: bool },
    Failed { paused: bool },
    Deferred(String),
    TakenOver,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct PassReport {
    pub(crate) verified: usize,
    pub(crate) refused: usize,
    pub(crate) failed: usize,
    pub(crate) deferred: usize,
    pub(crate) paused: usize,
    pub(crate) measured: Vec<Measured>,
}

impl PassReport {
    fn note(&mut self, settled: &Settled) {
        match settled {
            Settled::Verified => self.verified += 1,
            Settled::Refused { paused } => {
                self.refused += 1;
                self.paused += usize::from(*paused);
            }
            Settled::Failed { paused } => {
                self.failed += 1;
                self.paused += usize::from(*paused);
            }
            Settled::Deferred(_) | Settled::TakenOver => self.deferred += 1,
        }
    }
}

fn action_of(item: &PendingAction) -> Result<Action, Halt> {
    Action::from_code(&item.action).ok_or_else(|| {
        Halt::Refused(format!(
            "remedy {} names action `{}`, which Wright does not know",
            item.remedy, item.action
        ))
    })
}

async fn known_prior(
    owners: &Owners,
    item: &PendingAction,
    action: Action,
    claim: Claim,
) -> Result<Value, Halt> {
    let web = owners.persist.web();
    if let Some(prior) = &item.prior_state {
        return kept(web.wright_action_held(claim).await?).map(|()| prior.clone());
    }
    let prior = dispatch::prior(owners, item, action).await?;
    kept(web.record_wright_prior(claim, &prior).await?)?;
    Ok(prior)
}

fn kept(held: bool) -> Result<(), Halt> {
    if held { Ok(()) } else { Err(Halt::TakenOver) }
}

async fn act(
    owners: &Owners,
    item: &PendingAction,
    action: Action,
    claim: Claim,
) -> Result<Value, Halt> {
    let effect = match dispatch::seat(item, action)? {
        Some(seat) => match fleet::running(owners, seat).await? {
            Some(running) => {
                kept(owners.persist.web().wright_action_held(claim).await?)?;
                fleet::tell(owners, item, claim.id, &running, seat).await?
            }
            None => apply_owned(owners, item, action, claim).await?,
        },
        None => apply_owned(owners, item, action, claim).await?,
    };
    let applied = owners
        .persist
        .web()
        .mark_wright_applied(claim, &effect)
        .await?;
    kept(applied)?;
    Ok(effect)
}

async fn apply_owned(
    owners: &Owners,
    item: &PendingAction,
    action: Action,
    claim: Claim,
) -> Result<Value, Halt> {
    let prior = known_prior(owners, item, action, claim).await?;
    dispatch::apply(owners, item, action, claim.id, &prior).await
}

async fn drive(owners: &Owners, item: &PendingAction, claim: Claim) -> Result<Value, Halt> {
    let action = action_of(item)?;
    let effect = match (item.state.as_deref(), &item.effect) {
        (Some("applied"), Some(effect)) => effect.clone(),
        _ => act(owners, item, action, claim).await?,
    };
    if fleet::told(&effect) {
        return fleet::verify(owners, &effect).await;
    }
    dispatch::verify(owners, item, action, &effect).await
}

async fn settle(
    owners: &Owners,
    claim: Claim,
    result: Result<Value, Halt>,
) -> Result<Settled, PersistError> {
    let web = owners.persist.web();
    let (state, reason) = match result {
        Ok(effect) => {
            let verified = web.mark_wright_verified(claim, &effect).await?;
            return Ok(if verified {
                Settled::Verified
            } else {
                taken_over(claim.id)
            });
        }
        Err(Halt::TakenOver) => return Ok(taken_over(claim.id)),
        Err(Halt::Transient(reason)) => {
            tracing::warn!(action = claim.id, %reason, "wright: an action is left to resume later");
            return Ok(Settled::Deferred(reason));
        }
        Err(Halt::Refused(reason)) => ("refused", reason),
        Err(Halt::Failed(reason)) => ("failed", reason),
    };
    let paused = web
        .refuse_wright_action(claim, state, &reason, PAUSE_AFTER_REFUSALS)
        .await?;
    let Some(paused) = paused else {
        return Ok(taken_over(claim.id));
    };
    Ok(match state {
        "refused" => Settled::Refused { paused },
        _ => Settled::Failed { paused },
    })
}

fn taken_over(action: i64) -> Settled {
    tracing::info!(
        action,
        "wright: another pass took this action over; this one stops"
    );
    Settled::TakenOver
}

pub(crate) async fn run(
    owners: &Owners,
    item: &PendingAction,
) -> Result<Option<Settled>, PersistError> {
    let id = match item.action_id {
        Some(id) => id,
        None => {
            let claimed = owners
                .persist
                .web()
                .claim_wright_action(&item.remedy, item.problem_id, item.episode_id)
                .await?;
            let Some(id) = claimed else {
                return Ok(None);
            };
            id
        }
    };
    let claim = Claim {
        id,
        fence: item.fence,
    };
    let result = drive(owners, item, claim).await;
    settle(owners, claim, result).await.map(Some)
}

pub(crate) async fn pass(owners: &Owners) -> Result<PassReport, PersistError> {
    let web = owners.persist.web();
    let mut items = web
        .unfinished_wright_actions(RESUME_AFTER_SECS, BATCH)
        .await?;
    items.extend(web.due_wright_actions(BATCH).await?);
    let mut report = PassReport::default();
    for item in &items {
        match run(owners, item).await {
            Ok(Some(settled)) => report.note(&settled),
            Ok(None) => {}
            Err(e) => {
                tracing::warn!(error = %e, remedy = %item.remedy, problem = item.problem_id, "wright: a remedy could not be recorded")
            }
        }
    }
    report.measured = web
        .measure_wright_actions(TURN_OFF_AFTER_INEFFECTIVE)
        .await?;
    Ok(report)
}
