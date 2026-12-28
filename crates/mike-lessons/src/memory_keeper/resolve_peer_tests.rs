use anyhow::{Result, bail};
use chrono::Duration;

use super::*;
use crate::memory_keeper::goal_end::goal_end;

const PEERS: [&str; 7] = [
    "<hc from=\"ab12\">Please read inbox for WORDS now</hc>",
    "From session b8e75c9b: please read inbox for WORDS now",
    "Mail from moist (session 98f17bee-a22a-4320-9190-f4284ee0b132): read WORDS now",
    "Coordinator: please read inbox for WORDS now",
    "Another Claude session sent a message:\nplease read WORDS now",
    "<teammate-message teammate_id=\"angua\">read WORDS now</teammate-message>",
    "<agent-message from=\"angua\">read WORDS now</agent-message>",
];

fn now() -> Result<DateTime<Utc>> {
    Ok(DateTime::parse_from_rfc3339("2026-12-27T04:30:00Z")?.to_utc())
}

fn me() -> Uuid {
    Uuid::from_u128(1)
}

fn thread(slug: &str, goal: &str, last_checkpoint_at: DateTime<Utc>) -> ThreadFacts {
    ThreadFacts {
        slug: slug.to_owned(),
        title: "Second review of the stamps".to_owned(),
        goal: goal.to_owned(),
        goal_ends_at: goal_end(goal, last_checkpoint_at),
        status: "active".to_owned(),
        branch: None,
        worktree: None,
        last_session_uuid: None,
        last_checkpoint_at,
        linked_sessions: BTreeSet::from([me()]),
        checkout_dirs: BTreeSet::new(),
    }
}

fn picked(prompt: &str, threads: &[ThreadFacts]) -> Result<Option<String>> {
    let resolution = resolve(&ResolveInput {
        prompt: Some(prompt),
        session: SessionFacts {
            session_uuid: me(),
            cwd: None,
            branch: None,
            recent_turn_text: Vec::new(),
        },
        threads,
        now: now()?,
    });
    match resolution {
        Resolution::One(pick) => Ok(Some(pick.slug)),
        Resolution::None => Ok(None),
        several => bail!("expected at most one thread, got {several:?}"),
    }
}

#[test]
fn resolve_message_of_a_peer_picks_only_a_thread_it_names() -> Result<()> {
    let threads = [thread("stamp-review", "Review feedback on stamps", now()?)];
    for form in PEERS {
        let unnamed = form.replace("WORDS", "review feedback");
        assert_eq!(picked(&unnamed, &threads)?, None, "{unnamed}");
        let named = form.replace("WORDS", "the thread stamp-review");
        assert_eq!(
            picked(&named, &threads)?.as_deref(),
            Some("stamp-review"),
            "{named}"
        );
    }
    Ok(())
}

#[test]
fn resolve_peer_using_a_one_word_slug_as_a_word_names_no_thread() -> Result<()> {
    let threads = [thread("conditions", "Wait for the clacks", now()?)];
    let of = |words: &str| picked(&format!("<hc from=\"ab12\">{words}</hc>"), &threads);
    assert_eq!(of("the conditions are met")?, None);
    assert_eq!(of("read /post/conditions.json now")?, None);
    for words in [
        "read the thread conditions",
        "read artifacts/threads/conditions/worklog.md",
    ] {
        assert_eq!(of(words)?.as_deref(), Some("conditions"), "{words}");
    }
    Ok(())
}

#[test]
fn resolve_operator_file_name_is_not_the_thread_but_the_word_still_is() -> Result<()> {
    let threads = [thread("conditions", "Wait for the clacks", now()?)];
    for file in [
        "open conditions.json",
        "open post/conditions/a.txt",
        "open /post/conditions",
    ] {
        assert_eq!(picked(file, &threads)?, None, "{file}");
    }
    for said in ["how is conditions doing", "merge fix/conditions please"] {
        assert_eq!(
            picked(said, &threads)?.as_deref(),
            Some("conditions"),
            "{said}"
        );
    }
    Ok(())
}

#[test]
fn resolve_goal_past_its_end_is_left_out_until_a_checkpoint_or_its_name() -> Result<()> {
    let goal = "Until Friday 25 December 08:00 SAST no tower waits";
    let before = [thread("tower-watch", goal, now()? - Duration::days(4))];
    assert_eq!(picked("continue", &before)?, None);
    assert_eq!(
        picked("continue tower-watch", &before)?.as_deref(),
        Some("tower-watch")
    );
    let after = [thread("tower-watch", goal, now()? - Duration::days(1))];
    assert_eq!(picked("continue", &after)?.as_deref(), Some("tower-watch"));
    let running = [thread(
        "tower-watch",
        "Until 30 December 08:00 SAST no tower waits",
        now()? - Duration::days(1),
    )];
    assert_eq!(
        picked("continue", &running)?.as_deref(),
        Some("tower-watch")
    );
    Ok(())
}

#[test]
fn resolve_goal_end_without_a_zone_hides_only_past_every_reading() -> Result<()> {
    let goal = "Use the stamps before 09:00 on 25 December";
    let last = |moment: &str| -> Result<[ThreadFacts; 1]> {
        let checkpoint = DateTime::parse_from_rfc3339(moment)?.to_utc();
        Ok([thread("stamp-use", goal, checkpoint)])
    };
    let after_the_earliest = last("2026-12-25T15:00:00Z")?;
    assert_eq!(
        picked("continue", &after_the_earliest)?.as_deref(),
        Some("stamp-use")
    );
    let before = last("2026-12-24T15:00:00Z")?;
    assert_eq!(picked("continue", &before)?, None);
    let not_everywhere = DateTime::parse_from_rfc3339("2026-12-25T20:00:00Z")?.to_utc();
    assert!(!before[0].is_past_its_end(not_everywhere));
    Ok(())
}

#[test]
fn ranked_candidates_goal_past_its_end_is_not_offered() -> Result<()> {
    let checkpoint = now()? - Duration::days(4);
    let threads = [
        thread("tower-watch", "Until 25 December 08:00 SAST", checkpoint),
        thread("stamp-review", "Review the stamps", checkpoint),
    ];
    let offered = ranked_candidates(
        &ResolveInput {
            prompt: Some("how are the stamps"),
            session: SessionFacts {
                session_uuid: me(),
                cwd: None,
                branch: None,
                recent_turn_text: Vec::new(),
            },
            threads: &threads,
            now: now()?,
        },
        6,
    );
    let slugs: Vec<&str> = offered.iter().map(|pick| pick.slug.as_str()).collect();
    assert_eq!(slugs, ["stamp-review"]);
    Ok(())
}
