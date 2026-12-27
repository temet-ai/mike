use super::super::replay::ask_todays_model;
use super::{Asked, DateTime, PersistError, PersistHandle, Plan, Prepared, SettingsOverlay, Utc};

pub(super) async fn with_todays_answers(
    persist: &PersistHandle,
    asked: &Asked,
    overlay: &SettingsOverlay,
    now: DateTime<Utc>,
    prepared: Prepared,
    plan: Plan,
) -> Result<(Prepared, Plan, Option<String>), PersistError> {
    let composer = prepared
        .replay
        .filter(|_| plan.is_enough && !plan.wanted_from_today.is_empty());
    let Some(composer) = composer else {
        return Ok((prepared, plan, None));
    };
    let replayed = ask_todays_model(
        persist,
        overlay,
        composer,
        &plan.wanted_from_today,
        prepared.policy.whole_call,
    )
    .await?;
    let waiting = (replayed.left > 0).then(|| {
        format!(
            "today's model still has to answer {} test cases{}",
            replayed.left,
            match (replayed.is_elsewhere, replayed.is_unreachable) {
                (true, _) => ", which only the machine it runs on may ask it",
                (_, true) => " and cannot be reached",
                _ => "",
            }
        )
    });
    if replayed.asked == 0 {
        return Ok((prepared, plan, waiting));
    }
    let again = super::prepared(persist, asked, overlay, now).await?;
    let replanned = super::plan(&again.cases, &again.policy).unwrap_or(plan);
    Ok((again, replanned, waiting))
}
