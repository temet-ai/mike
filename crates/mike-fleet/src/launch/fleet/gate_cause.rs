use std::collections::BTreeSet;
use std::path::Path;
use std::time::Duration;

use uuid::Uuid;

use super::commit_maker::Unknown;
use super::definition::FleetDefinition;
use super::gate::Target;
use super::gate_blame::{Blame, Suspect, blame_with};
use super::gate_queue::{
    commit_passed, commits_since, mail, one_line, pre_existing_mail, seat_mail, unknown_makers_mail,
};
use super::gate_rerun::{only_timeouts_that_pass, rerun_timeouts};
use super::plan::ControlSeats;
use crate::store::persistence::PersistHandle;

pub(super) const LOOK_AGAIN_AFTER: [Duration; 3] = [
    Duration::from_secs(1),
    Duration::from_secs(4),
    Duration::from_secs(15),
];

type Of<'a> = (&'a PersistHandle, &'a FleetDefinition, &'a str);

pub(super) async fn tell(
    (persist, def, run): Of<'_>,
    target: &Target,
    (output, log): (&str, &Path),
    owners: &BTreeSet<Uuid>,
    look_again_after: &[Duration],
) {
    let reruns = rerun_timeouts(persist, def, run, target, output).await;
    let command = def.gate.command.as_str();
    let commit = target.commit.as_str();
    let coordinator = ControlSeats::recorded(def).coordinator;
    let blame = match blamed((persist, def, run), commit, output, look_again_after).await {
        Ok(Some(blame)) => blame,
        nobody => {
            if let Some(to) = coordinator.filter(|_| !only_timeouts_that_pass(&reruns)) {
                let text = match nobody {
                    Err(_) => unknown_makers_mail,
                    Ok(_) => pre_existing_mail,
                };
                mail(persist, to, &text(command, commit, &reruns, output, log)).await;
            }
            return;
        }
    };
    let suspects = suspect_sessions(def, &blame);
    for (session, suspect) in &suspects {
        if !owners.contains(session) && !only_timeouts_that_pass(&reruns) {
            let body = seat_mail(command, commit, suspect, &reruns, output, log);
            mail(persist, *session, &body).await;
        }
    }
    if let Some(to) = coordinator.filter(|to| !suspects.iter().any(|(seat, _)| seat == to)) {
        mail(persist, to, &one_line(command, commit, &blame, &reruns)).await;
    }
}

async fn blamed(
    of: Of<'_>,
    failed: &str,
    output: &str,
    look_again_after: &[Duration],
) -> Result<Option<Blame>, Unknown> {
    for wait in look_again_after {
        if let Ok(blame) = blamed_now(of, failed, output).await {
            return Ok(blame);
        }
        tokio::time::sleep(*wait).await;
    }
    blamed_now(of, failed, output).await
}

async fn blamed_now(of: Of<'_>, failed: &str, output: &str) -> Result<Option<Blame>, Unknown> {
    let looked = async {
        let (persist, def, _) = of;
        let passed = last_passing(of, failed).await?;
        let decider = crate::llm::decisions::ambient::decider(super::gate_blame_jev::POINT);
        let readers = (Some(persist), decider.as_ref());
        blame_with(readers, def, passed.as_deref(), failed, output).await
    };
    looked.await.inspect_err(Unknown::log)
}

async fn last_passing(
    (persist, def, run): Of<'_>,
    failed: &str,
) -> Result<Option<String>, Unknown> {
    let before = commits_since(&def.repo, None, failed).await?;
    for commit in before.iter().rev().skip(1) {
        if commit_passed(persist, def, run, commit).await == Some(Some(true)) {
            return Ok(Some(commit.clone()));
        }
    }
    Ok(None)
}

fn suspect_sessions<'a>(def: &FleetDefinition, blame: &'a Blame) -> Vec<(Uuid, &'a Suspect)> {
    let Blame::Suspects(suspects) = blame else {
        return Vec::new();
    };
    let mut sessions: Vec<(Uuid, &Suspect)> = Vec::new();
    for suspect in suspects {
        if let Some(session) = session_of_seat(def, &suspect.seat)
            && !sessions.iter().any(|(seen, _)| *seen == session)
        {
            sessions.push((session, suspect));
        }
    }
    sessions
}

fn session_of_seat(def: &FleetDefinition, seat: &str) -> Option<Uuid> {
    def.tasks
        .values()
        .find(|task| task.seat.as_deref() == Some(seat))
        .and_then(|task| task.session.as_deref())
        .and_then(|session| session.trim().parse().ok())
}

#[cfg(test)]
#[path = "gate_cause_tests.rs"]
mod tests;
