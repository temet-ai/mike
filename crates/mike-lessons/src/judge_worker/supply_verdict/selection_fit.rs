use std::sync::{Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};
use serde_json::to_value;

use super::Tick;
use super::fit_trial::{review, take_out_when_slow};
use crate::lesson_use::evidence::Basis;
use crate::lesson_use::examples::{Example, examples, manifest, records_at};
use crate::lesson_use::ledger::LessonRecord;
use crate::lesson_use::standing::{Retired, Standing, withdrawn};
use crate::lesson_use::sync::sync_lesson_examples;
use crate::lesson_use::{Decision, Outcome, Refit, TooLittle, refit};
use crate::store::persistence::knowledge_repo::KnowledgePersist as _;
use crate::store::persistence::lesson_fits::CANDIDATE;
use crate::store::persistence::lessons::selection::{FitRow, NewestFit, TakenBackBy};
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const FIT_EVERY_MINUTES: i64 = 60;

pub(super) async fn refresh(
    persist: &PersistHandle,
    tick: &mut Tick,
    (now, fits): (DateTime<Utc>, bool),
) {
    let Tick::Ran(pass) = tick else {
        return;
    };
    if let Err(error) = learn(persist, now, fits).await {
        tracing::warn!(%error, "lesson selection: nothing learnt from the newest receipts");
        pass.storage_failed(error.to_string());
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Handled {
    evidence: String,
    fitted: bool,
    at: DateTime<Utc>,
}

static HANDLED: Mutex<Option<Handled>> = Mutex::new(None);

fn handled(evidence: &str) -> Option<Handled> {
    let last = HANDLED.lock().unwrap_or_else(PoisonError::into_inner);
    last.clone().filter(|last| last.evidence == evidence)
}

fn is_due(last: Option<&NewestFit>, before: Option<&Handled>, now: DateTime<Utc>) -> bool {
    let is_an_hour_ago = |at: DateTime<Utc>| now - at >= Duration::minutes(FIT_EVERY_MINUTES);
    if last.is_some_and(|fit| fit.on_trial) {
        return before.is_none_or(|before| is_an_hour_ago(before.at));
    }
    last.is_none_or(|fit| is_an_hour_ago(fit.fitted_at))
        && before.is_none_or(|before| !before.fitted)
}

struct AsRead {
    known_at: DateTime<Utc>,
    basis: Basis,
}

struct Read {
    records: Option<Vec<LessonRecord>>,
    examples: Vec<Example>,
    withdrawn: Vec<Retired>,
    standing: Vec<Standing>,
    candidate: Option<Standing>,
    as_read: AsRead,
}

async fn learn(
    persist: &PersistHandle,
    now: DateTime<Utc>,
    fits: bool,
) -> Result<(), PersistError> {
    let lessons = persist.lessons();
    let cannot_run = take_out_what_cannot_run(persist).await?;
    let Some(embedder) = persist.knowledge().current_semantic_embedder().await? else {
        return Ok(());
    };
    let mark = lessons.selection_evidence_mark().await?;
    let evidence = format!("{}|{mark}", embedder.embedder_key);
    let before = handled(&evidence);
    let last = lessons.newest_selection_fit().await?;
    let is_due = fits && is_due(last.as_ref(), before.as_ref(), now);
    let taken_out = (is_due && take_out_when_slow(persist, now).await?) || cannot_run;
    if before.is_some() && !is_due && !taken_out {
        return Ok(());
    }
    let embedder = (embedder.embedder_key.as_str(), embedder.model.as_str());
    let read = read(persist, embedder, (before.is_none(), now)).await?;
    let is_out = taken_out || !read.withdrawn.is_empty();
    let fit_now = fits && (is_due || is_out);
    let last = last.map(|fit| fit.manifest).filter(|_| !is_out);
    let fitted = act_on(persist, read, fit_now, (last, now)).await?;
    *HANDLED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Handled {
        evidence,
        fitted,
        at: now,
    });
    Ok(())
}

async fn read(
    persist: &PersistHandle,
    embedder: (&str, &str),
    (needs_rebuild, now): (bool, DateTime<Utc>),
) -> Result<Read, PersistError> {
    let lessons = persist.lessons();
    let known_at = lessons.newest_lesson_receipt_at().await?.unwrap_or(now);
    let standing = lessons.standing_selections().await?;
    let candidate = lessons.candidate_on_trial().await?;
    let found = lessons.selection_evidence(known_at, embedder).await?;
    let as_read = AsRead {
        known_at,
        basis: found.basis.clone(),
    };
    let read = off_the_runtime(move || {
        let examples = examples(&found, known_at);
        let mut gone = withdrawn(&standing, &examples);
        gone.extend(withdrawn(candidate.as_slice(), &examples));
        Read {
            records: needs_rebuild.then(|| records_at(&found, known_at)),
            withdrawn: gone,
            examples,
            standing,
            candidate,
            as_read,
        }
    })
    .await?;
    if let Some(records) = &read.records {
        rebuild(
            persist,
            (records, &read.examples),
            &read.as_read,
            embedder.1,
        )
        .await?;
    }
    Ok(read)
}

async fn act_on(
    persist: &PersistHandle,
    read: Read,
    fit_now: bool,
    (last, now): (Option<String>, DateTime<Utc>),
) -> Result<bool, PersistError> {
    let is_empty = read.examples.is_empty() && read.standing.is_empty();
    let on = (read.examples, read.standing);
    match read.candidate.filter(|_| fit_now) {
        Some(candidate) => {
            review(persist, on, candidate, (read.as_read.known_at, now)).await?;
            Ok(false)
        }
        None if fit_now && !is_empty => {
            fit_on(persist, on, read.as_read, last).await?;
            Ok(true)
        }
        None => {
            persist
                .lessons()
                .take_back_selection_fits(&read.withdrawn, TakenBackBy::Mike)
                .await?;
            Ok(fit_now)
        }
    }
}

async fn take_out_what_cannot_run(persist: &PersistHandle) -> Result<bool, PersistError> {
    let out = persist.lessons().fits_that_cannot_run().await?;
    persist
        .lessons()
        .take_back_selection_fits(&out, TakenBackBy::Mike)
        .await
}

async fn rebuild(
    persist: &PersistHandle,
    (records, examples): (&[LessonRecord], &[Example]),
    as_read: &AsRead,
    model: &str,
) -> Result<(), PersistError> {
    let rows = persist
        .lessons()
        .replace_lesson_receipt_records(records, as_read.known_at, model, &as_read.basis)
        .await?;
    let synced = sync_lesson_examples(persist, examples).await?;
    tracing::debug!(rows, ?synced, "lesson selection: live records rebuilt");
    Ok(())
}

pub(super) async fn off_the_runtime<T: Send + 'static>(
    work: impl FnOnce() -> T + Send + 'static,
) -> Result<T, PersistError> {
    tokio::task::spawn_blocking(work)
        .await
        .map_err(|error| PersistError::DataInvariant(format!("lesson selection: {error}")))
}

async fn fit_on(
    persist: &PersistHandle,
    (examples, standing): (Vec<Example>, Vec<Standing>),
    as_read: AsRead,
    last: Option<String>,
) -> Result<(), PersistError> {
    if last == Some(manifest(&examples)) {
        return Ok(());
    }
    let running = standing.first().map(|running| running.fit.fit_id);
    let count = examples.len();
    let known_at = as_read.known_at;
    let outcome = off_the_runtime(move || refit(&examples, &standing, known_at)).await?;
    let row = match outcome {
        Outcome::Fitted(refit) => fitted_row(*refit, as_read, running)?,
        Outcome::TooLittle(why) => too_little_row(&why, as_read, running)?,
    };
    let id = persist.lessons().store_selection_fit(&row).await?;
    tracing::info!(
        id,
        decision = row.decision,
        reason = %row.reason,
        examples = count,
        "lesson selection: fitted"
    );
    Ok(())
}

fn fitted_row(refit: Refit, as_read: AsRead, running: Option<i64>) -> Result<FitRow, PersistError> {
    Ok(FitRow {
        known_at: refit.known_at,
        manifest: refit.manifest,
        decision: match refit.decision {
            Decision::Proven => CANDIDATE,
            Decision::KeptWhatRuns => "kept_what_runs",
            Decision::TookBack => "took_back",
        },
        reason: refit.reason,
        compared_with: running,
        model: Some(to_value(&refit.model)?),
        report: to_value(&refit.report)?,
        retired: refit.retired,
        learnt_from: refit.learnt_from,
        exclusions_known: as_read.basis.exclusions,
    })
}

fn too_little_row(
    why: &TooLittle,
    as_read: AsRead,
    running: Option<i64>,
) -> Result<FitRow, PersistError> {
    let retired = why.retired();
    let went_out: String = retired
        .iter()
        .map(|one| format!(". Fit {} goes out: {}", one.fit_id, one.why))
        .collect();
    Ok(FitRow {
        known_at: as_read.known_at,
        manifest: why.manifest.clone(),
        decision: "too_little",
        reason: format!(
            "{} lessons that applied and {} that did not, from {} session families, to train on; {} of each and {} families are needed{went_out}",
            why.train.applied,
            why.train.beside,
            why.train.families_where_known,
            why.of_each_wanted,
            why.families_wanted
        ),
        compared_with: running,
        model: None,
        report: to_value(why)?,
        retired,
        learnt_from: Vec::new(),
        exclusions_known: as_read.basis.exclusions,
    })
}

#[cfg(test)]
#[path = "selection_fit_tests.rs"]
mod tests;
