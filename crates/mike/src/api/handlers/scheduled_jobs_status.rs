use crate::scheduled_jobs::{Job, JobView};
use crate::store::persistence::state::mike_now::WorkerRoleRow;
use crate::store::persistence::state::workers::WorkerRow;

pub(crate) fn fill(view: &mut JobView, job: &Job, roles: &[WorkerRoleRow]) {
    let leased_role = crate::scheduled_jobs::spec::spec_of(job)
        .and_then(|spec| spec.role)
        .map(|role| role.name);
    match leased_role {
        Some(role) => {
            view.role_status = roles
                .iter()
                .find(|row| row.role == role)
                .map(|row| row.status.clone());
        }
        None => {
            let row = crate::worker_state::find(&crate::scheduled_jobs::spec::name_of(job))
                .map(|record| record.row());
            let (status, reason) = worker_status(row.as_ref());
            view.worker_status = Some(status.to_owned());
            view.worker_status_reason = reason;
        }
    }
}

pub(crate) fn worker_status(row: Option<&WorkerRow>) -> (&'static str, Option<String>) {
    let Some(row) = row else {
        return ("not_started", None);
    };
    let skip = row.last_skip.clone();
    match row.last_outcome.as_deref() {
        Some("declined") => ("declined", skip),
        Some("skipped")
            if skip
                .as_deref()
                .is_some_and(|skip| skip == "toggle_off" || skip == "disabled_setting") =>
        {
            ("off", skip)
        }
        Some("started") => ("running", None),
        _ => ("idle", None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(outcome: &str, skip: Option<&str>) -> WorkerRow {
        WorkerRow {
            last_outcome: Some(outcome.to_owned()),
            last_skip: skip.map(str::to_owned),
            ..WorkerRow::default()
        }
    }

    #[test]
    fn worker_status_tells_declined_off_running_and_idle_apart() {
        assert_eq!(
            worker_status(Some(&row("declined", Some("no_checkout")))),
            ("declined", Some("no_checkout".to_owned()))
        );
        assert_eq!(
            worker_status(Some(&row("skipped", Some("disabled_setting")))).0,
            "off"
        );
        assert_eq!(worker_status(Some(&row("started", None))).0, "running");
        assert_eq!(worker_status(Some(&row("waiting", None))).0, "idle");
        assert_eq!(worker_status(None).0, "not_started");
    }
}
