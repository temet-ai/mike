use std::collections::BTreeSet;

use serde_json::{Value, json};
use uuid::Uuid;

use super::brief::{self, EVIDENCE_INPUT, evidence};
use super::{RunMode, RunRequest, thread};
use crate::mike_state::MikeState;
use crate::store::persistence::wright::{Pick, RootCausePick};
use crate::store::persistence::wright_repo::WrightPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

pub(crate) async fn request_for(
    persist: &PersistHandle,
    pick: Pick,
) -> Result<Option<RunRequest>, PersistError> {
    build_request(persist, pick.problem_id, pick.episode_id, None).await
}

pub(crate) async fn root_cause_request_for(
    persist: &PersistHandle,
    pick: &RootCausePick,
) -> Result<Option<RunRequest>, PersistError> {
    build_request(persist, pick.problem_id, pick.episode_id, Some(pick)).await
}

async fn cause_of(persist: &PersistHandle, problem_id: i64) -> Result<Option<i64>, PersistError> {
    let web = persist.wright();
    if let Some(cause) = web.wright_cause_of(problem_id).await? {
        return Ok(Some(cause));
    }
    web.assign_wright_causes().await?;
    web.wright_cause_of(problem_id).await
}

async fn build_request(
    persist: &PersistHandle,
    problem_id: i64,
    episode_id: i64,
    root: Option<&RootCausePick>,
) -> Result<Option<RunRequest>, PersistError> {
    let web = persist.wright();
    let Some(problem) = web.wright_problem(problem_id).await? else {
        return Ok(None);
    };
    let Some(episode) = web.wright_episode(episode_id).await? else {
        return Ok(None);
    };
    let Some(cause) = cause_of(persist, problem_id).await? else {
        return Ok(None);
    };
    let record = web.wright_cause_thread(cause).await?;
    let state = crate::mike_state::cache().current();
    let mut doc = evidence(&problem, &episode, root);
    doc["cause"] = json!({
        "cause_id": cause,
        "open_problems": record.problems_total,
        "problems": record.problems.0,
    });
    doc["about_machines"] = about_machines(&episode.evidence, &state);
    doc["runs_on"] = machine(&state, persist.host_machine());
    let mut inputs = vec![(EVIDENCE_INPUT.to_owned(), doc)];
    inputs.extend(thread::inputs(&record));
    Ok(Some(RunRequest {
        problem_id: Some(problem.id),
        followup_id: root.map(|pick| pick.followup_id),
        continues: record.last_finding(),
        ..RunRequest::new(
            RunMode::Investigate,
            brief::brief(&problem, &episode, &record, root),
            inputs,
        )
    }))
}

fn named_machines(evidence: &Value) -> BTreeSet<Uuid> {
    let one = |value: &Value| value.as_str().and_then(|text| text.parse().ok());
    let mut named: BTreeSet<Uuid> = ["holder_machine", "machine_uuid"]
        .iter()
        .filter_map(|key| one(&evidence[key]))
        .collect();
    named.extend(
        evidence["machines"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(one),
    );
    named
}

pub(crate) fn about_machines(evidence: &Value, state: &MikeState) -> Value {
    named_machines(evidence)
        .into_iter()
        .map(|uuid| machine(state, Some(uuid)))
        .collect()
}

fn machine(state: &MikeState, uuid: Option<Uuid>) -> Value {
    let row = state
        .machines
        .iter()
        .find(|row| Some(row.machine_uuid) == uuid);
    json!({
        "machine_uuid": uuid,
        "name": row.and_then(|row| row.name.as_deref()),
        "up": row.map(|row| row.up),
        "build": row.and_then(|row| row.build_version.as_deref()),
        "build_sha": row.and_then(|row| row.build_sha.as_deref()),
    })
}
