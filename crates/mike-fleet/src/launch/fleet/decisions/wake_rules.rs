use std::sync::LazyLock;

use chrono::Utc;
use regex::Regex;
use uuid::Uuid;

use super::wake::{Mail, SeatContext};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::fleet_repo::FleetPersist as _;

static STOPS_THE_SEAT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(?:urgent|hold off|stop (?:work|editing|what|now|the)|(?:do not|don't) (?:commit|push|edit|touch|merge|delete|run|start)",
        r"|please revert|you (?:broke|overwrote|reverted)|(?:blocked|waiting|waits?) (?:on|for) (?:you|your))\b",
    ))
    .ok()
});

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Dependency {
    pub sender_waits: bool,
    pub sent_before: i64,
    pub unread: i64,
    pub is_working: Option<bool>,
    pub idle_minutes: Option<i64>,
}

fn names_an_owned_file(files: &[String], body: &str) -> bool {
    files
        .iter()
        .map(|file| file.trim_end_matches(['/', '*']))
        .any(|file| file.contains('/') && body.contains(file))
}

pub fn rule_on_the_text(files: &[String], body: &str) -> Option<&'static str> {
    if STOPS_THE_SEAT.as_ref().is_some_and(|re| re.is_match(body)) {
        return Some("stops_the_seat");
    }
    names_an_owned_file(files, body).then_some("names_an_owned_file")
}

pub fn must_wake(
    seat: &SeatContext,
    mail: &Mail<'_>,
    dependency: &Dependency,
) -> Option<&'static str> {
    if dependency.sender_waits {
        return Some("sender_is_blocked");
    }
    let task = seat.def.tasks.get(&seat.task);
    let files = task.map_or(&[][..], |task| task.files.as_slice());
    rule_on_the_text(files, mail.body)
}

pub async fn dependency(
    persist: &PersistHandle,
    seat: &SeatContext,
    mail: &Mail<'_>,
    from: Uuid,
) -> Option<Dependency> {
    let known = persist
        .fleet()
        .mail_dependency(
            (mail.to, from),
            (&seat.run, &seat.task),
            (mail.body, mail.message_uuid),
        )
        .await
        .inspect_err(|error| {
            tracing::warn!(run = %seat.run, %error, "fleet wake check: what the sender waits for could not be read, so the message wakes the seat");
        })
        .ok()?;
    let last = match persist.resolve_session_db_id(&mail.to.to_string()).await {
        Ok(Some(id)) => persist.fleet().seat_last_step(id).await.ok().flatten(),
        _ => None,
    };
    Some(Dependency {
        sender_waits: known.sender_waits,
        sent_before: known.sent_before,
        unread: known.unread,
        is_working: last.as_ref().map(|step| step.is_working),
        idle_minutes: last.map(|step| (Utc::now() - step.at).num_minutes().max(0)),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::launch::fleet::decisions::config::Mode;
    use crate::launch::fleet::definition::{FleetDefinition, TaskDefinition};

    fn seat() -> SeatContext {
        let mut def = FleetDefinition::default();
        def.tasks.insert(
            "T1".into(),
            TaskDefinition {
                files: vec!["src/parser/".into(), "README.md".into()],
                ..TaskDefinition::default()
            },
        );
        SeatContext {
            def,
            seat: "worker-T1".into(),
            task: "T1".into(),
            mode: Mode::On,
            fleet_id: 1,
            run: "run".into(),
            sender_task: None,
        }
    }

    fn why(body: &str, dependency: Dependency) -> Option<&'static str> {
        let mail = Mail {
            to: Uuid::nil(),
            from: Some(Uuid::max()),
            in_reply_to_id: None,
            body,
            sender_label: None,
            message_uuid: None,
        };
        must_wake(&seat(), &mail, &dependency)
    }

    #[test]
    fn a_blocked_sender_a_stop_and_an_owned_file_always_wake() {
        let blocked = Dependency {
            sender_waits: true,
            ..Dependency::default()
        };
        assert!(why("fyi", blocked).is_some());
        for body in [
            "Please don't commit yet, main is red",
            "I am waiting for your types",
            "You overwrote my change",
            "src/parser/lexer.rs no longer builds",
        ] {
            assert!(why(body, Dependency::default()).is_some(), "{body}");
        }
    }

    #[test]
    fn ordinary_news_is_left_to_the_model() {
        for body in [
            "T4 landed its docs",
            "README.md is translated",
            "The build waits for a slot",
        ] {
            assert_eq!(why(body, Dependency::default()), None, "{body}");
        }
    }
}
