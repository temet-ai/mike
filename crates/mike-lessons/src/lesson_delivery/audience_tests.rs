use super::*;
use crate::session_state::{LaunchedFor, Launcher};

fn view(kind: Option<SessionKind>) -> SessionView {
    SessionView {
        kind,
        ..SessionView::unknown(1)
    }
}

#[test]
fn audience_interactive_and_unknown_sessions_are_operator() {
    for kind in [
        Some(SessionKind::Interactive),
        Some(SessionKind::Unknown),
        None,
    ] {
        assert_eq!(
            of_view(Some(&view(kind)), Some("/mnt/data/projects/x")),
            SessionAudience::Operator,
            "{kind:?}"
        );
    }
}

#[test]
fn audience_stage_seat_and_program_sessions_are_unattended() {
    for kind in [
        SessionKind::Stage,
        SessionKind::FleetSeat,
        SessionKind::Template,
        SessionKind::Print,
        SessionKind::Codex,
    ] {
        assert_eq!(
            of_view(Some(&view(Some(kind))), None),
            SessionAudience::Unattended,
            "{kind:?}"
        );
    }
}

#[test]
fn audience_undecided_session_in_a_stage_folder_is_unattended() {
    let stage_cwd = "/srv/temet-proxy/.temet/worktrees/mike-604";
    assert_eq!(
        of_view(Some(&view(None)), Some(stage_cwd)),
        SessionAudience::Unattended
    );
    assert_eq!(
        of_view(Some(&view(Some(SessionKind::Unknown))), Some(stage_cwd)),
        SessionAudience::Unattended
    );
}

#[test]
fn audience_session_with_no_view_is_unattended() {
    assert_eq!(
        of_view(None, Some("/mnt/data/projects/x")),
        SessionAudience::Unattended
    );
}

#[test]
fn audience_session_mike_has_not_seen_yet_follows_its_cwd() {
    assert_eq!(
        of_seen(&Seen::NotYet, Some("/mnt/data/projects/x")),
        SessionAudience::Operator
    );
    assert_eq!(
        of_seen(
            &Seen::NotYet,
            Some("/srv/temet-proxy/.claude/worktrees/issue-604")
        ),
        SessionAudience::Unattended
    );
    assert_eq!(
        of_seen(&Seen::Unread, Some("/mnt/data/projects/x")),
        SessionAudience::Unattended
    );
}

fn launched(kind: SessionKind, launcher: Launcher, launched_for: LaunchedFor) -> SessionView {
    SessionView {
        launcher: Some(launcher),
        launched_for: Box::new(launched_for),
        ..view(Some(kind))
    }
}

fn reviewer() -> LaunchedFor {
    LaunchedFor {
        stage: Some("review".to_owned()),
        role: Some("reviewer".to_owned()),
        ..LaunchedFor::default()
    }
}

#[test]
fn audience_program_session_carries_its_stage_key() {
    for (kind, attended) in [
        (SessionKind::Stage, false),
        (SessionKind::Interactive, true),
    ] {
        assert_eq!(
            of_view(Some(&launched(kind, Launcher::TemetWork, reviewer())), None),
            SessionAudience::Stage {
                key: "temet_work:reviewer".to_owned(),
                attended
            },
            "{kind:?}"
        );
    }
}

#[test]
fn audience_session_a_person_started_carries_no_stage_key() {
    assert_eq!(
        of_view(
            Some(&launched(
                SessionKind::Interactive,
                Launcher::Person,
                reviewer()
            )),
            None
        ),
        SessionAudience::Operator
    );
}

const FINISH_THE_WORK: &str = "Treat a task as finished only when the change is pushed, merged and deployed, and any linked issue is closed.";
const CODE_LESSON: &str = "Keep test runs out of the real mike capture database.";

fn lesson(text: &str) -> crate::lesson_cache::InjectableLesson {
    crate::lesson_cache::InjectableLesson {
        id: 1,
        kind: "preference".to_owned(),
        text: text.to_owned(),
        topic: None,
        agent_id: None,
        revision: 1,
        route: crate::lesson_cache::LessonRoute::Injection,
        source_session: None,
        audience: Some(crate::lesson_cache::LessonAudience::Any),
        situational: false,
    }
}

#[tokio::test]
async fn audience_of_a_seat_leaves_out_what_its_runs_rules_forbid_from_its_first_prompt()
-> anyhow::Result<()> {
    let Some(db) = crate::store::persistence::test_support::acquire_ephemeral_db().await? else {
        anyhow::bail!("MIKE_TEST_ADMIN_URL required");
    };
    let persist = db.persist().await?;
    let pool = persist.pool();
    let project = crate::store::persistence::test_support::seed_project(pool, "/repo").await?;
    let run = format!("fleet-rules-{}", Uuid::new_v4());
    let (unseen, seat, outside) = (Uuid::new_v4(), Uuid::new_v4(), Uuid::new_v4());
    sqlx::query("INSERT INTO launch.runs (run_id, backend) VALUES ($1, 'none')")
        .bind(&run)
        .execute(pool)
        .await?;
    sqlx::query("INSERT INTO launch.fleets (slug, run_id, definition) VALUES ($1, $1, $2)")
        .bind(&run)
        .bind(serde_json::json!({"rules": [
            "No session opens a pull request, deploys, closes or comments on an issue.",
            "Build and test only through scripts/cx.",
        ]}))
        .execute(pool)
        .await?;
    sqlx::query(
        "INSERT INTO launch.launches (session_uuid, run_id, seat, backend, folder)
         SELECT session, $2, 'rust-T1', 'none', '/repo' FROM unnest($1::uuid[]) session",
    )
    .bind(vec![unseen, seat])
    .bind(&run)
    .execute(pool)
    .await?;
    sqlx::query(
        "INSERT INTO sessions.sessions (session_uuid, project_id, kind, first_seen, last_seen)
         VALUES ($1, $2, 'fleet_seat', now(), now())",
    )
    .bind(seat)
    .bind(project)
    .execute(pool)
    .await?;
    for session in [unseen, seat] {
        let audience = of_session(Some(&persist), &session.to_string(), Some("/repo")).await;
        assert_eq!(audience.code(), "fleet_seat");
        assert!(!audience.admits(&lesson(FINISH_THE_WORK)), "{audience:?}");
        assert!(audience.admits(&lesson(CODE_LESSON)), "{audience:?}");
    }
    let person = of_session(Some(&persist), &outside.to_string(), Some("/repo")).await;
    assert_eq!(person, SessionAudience::Operator);
    db.cleanup().await
}
