use chrono::{DateTime, Duration, Utc};
use serde::Serialize;

use super::selection_fit::off_the_runtime;
use crate::lesson_use::confirm::{Confirmation, Verdict, confirm};
use crate::lesson_use::examples::Example;
use crate::lesson_use::faults;
use crate::lesson_use::in_time::{MachineTimes, in_time, too_slow};
use crate::lesson_use::standing::{Retired, Standing};
use crate::store::persistence::lessons::selection::TakenBackBy;
use crate::store::persistence::lessons_repo::LessonsPersist as _;
use crate::store::persistence::{PersistError, PersistHandle};

const A_RUNNING_FIT_IS_TIMED_OVER_DAYS: i64 = 7;

#[derive(Debug, Serialize)]
struct Trial {
    confirmation: Confirmation,
    timing: Vec<MachineTimes>,
}

impl Trial {
    fn how(&self) -> String {
        let prompts: i64 = self.timing.iter().map(|one| one.newest).sum();
        format!(
            "It proved so again on {} new session families, and was timed in {prompts} real prompts",
            self.confirmation.new_cases.used_families
        )
    }
}

pub(super) async fn take_out_when_slow(
    persist: &PersistHandle,
    now: DateTime<Utc>,
) -> Result<bool, PersistError> {
    let lessons = persist.lessons();
    let Some(running) = lessons.selection_in_force().await? else {
        return Ok(false);
    };
    let since = now - Duration::days(A_RUNNING_FIT_IS_TIMED_OVER_DAYS);
    let Some(why) = too_slow(&lessons.fit_times(running.fit_id, (since, now)).await?) else {
        return Ok(false);
    };
    let slow = Retired {
        fit_id: running.fit_id,
        why,
    };
    lessons
        .take_back_selection_fits(&[slow], TakenBackBy::Mike)
        .await
}

fn tell(fit_id: i64, verdict: &Verdict) {
    tracing::info!(fit_id, ?verdict, "lesson selection: candidate reviewed");
}

pub(super) async fn review(
    persist: &PersistHandle,
    (examples, standing): (Vec<Example>, Vec<Standing>),
    candidate: Standing,
    (known_at, now): (DateTime<Utc>, DateTime<Utc>),
) -> Result<(), PersistError> {
    let lessons = persist.lessons();
    let fit_id = candidate.fit.fit_id;
    let timing = lessons
        .fit_times(fit_id, (candidate.fit.learnt_until, now))
        .await?;
    let timed = in_time(&timing);
    let (mut out, confirmation) = off_the_runtime(move || {
        (
            faults(&standing, &examples, known_at),
            confirm(&candidate, &examples),
        )
    })
    .await?;
    let verdict = confirmation.verdict(timed, now);
    tell(fit_id, &verdict);
    match verdict {
        Verdict::Waits(why) => lessons.keep_on_trial(fit_id, &why).await?,
        Verdict::Fails(why) => out.push(Retired { fit_id, why }),
        Verdict::Holds => {
            let trial = Trial {
                confirmation,
                timing,
            };
            let (how, trial) = (trial.how(), serde_json::to_value(&trial)?);
            lessons.put_in_force(fit_id, (&how, &trial)).await?;
        }
    }
    lessons
        .take_back_selection_fits(&out, TakenBackBy::Mike)
        .await?;
    Ok(())
}

#[cfg(test)]
#[path = "fit_trial_tests.rs"]
mod tests;
