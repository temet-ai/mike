use reqwest::StatusCode;
use uuid::Uuid;

use super::db_tests::{get, serve};
use crate::store::persistence::location_instructions::LocationInstructions;
use crate::store::persistence::project_state::{
    CheckKind, CheckSetter, InstructionFile, InstructionKind,
};
use crate::store::persistence::test_support::{seed_named_machine, seed_project};

#[tokio::test]
async fn project_state_route_lists_location_facts() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let pool = served.persist.pool();
    let machine = Uuid::new_v4();
    seed_named_machine(pool, machine, "facthost").await?;
    let root = format!("/srv/state-route-{}", machine.simple());
    let project = seed_project(pool, &root).await?;
    let location: Uuid = sqlx::query_scalar(
        "INSERT INTO projects.locations (project_id, machine_uuid, root_path, replacement_done_at)
         VALUES ($1, $2, $3, now()) RETURNING location_uuid",
    )
    .bind(project)
    .bind(machine)
    .bind(&root)
    .fetch_one(pool)
    .await?;
    served
        .persist
        .record_location_instructions(
            machine,
            &[LocationInstructions {
                location_uuid: location,
                default_branch: Some("main".to_owned()),
                files: vec![InstructionFile {
                    rel_path: "AGENTS.md".to_owned(),
                    kind: InstructionKind::AgentsMd,
                    sha256: "0123456789abcdef".repeat(4),
                    bytes: 10,
                }],
            }],
        )
        .await?;
    served
        .persist
        .set_project_check(project, CheckKind::Test, "make test", CheckSetter::Operator)
        .await?;

    let (status, body) = get(&served.base, &format!("/api/projects/{project}/state")).await?;
    let (unknown, _) = get(&served.base, "/api/projects/no-such-project-anywhere/state").await?;
    served.server.abort();
    served.db.cleanup().await?;

    assert_eq!(status, StatusCode::OK);
    let located = &body["project"]["locations"][0];
    assert_eq!(located["location_uuid"], location.to_string());
    assert_eq!(located["machine_name"], "facthost");
    assert_eq!(located["default_branch"], "main");
    assert_eq!(located["instruction_files"][0]["rel_path"], "AGENTS.md");
    assert_eq!(body["project"]["checks"]["test"]["command"], "make test");
    assert_eq!(body["placement_by_machine"][0]["machine_name"], "facthost");
    assert_eq!(unknown, StatusCode::NOT_FOUND);
    Ok(())
}

#[tokio::test]
async fn project_state_lists_its_work() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let pool = served.persist.pool();
    let machine = Uuid::new_v4();
    seed_named_machine(pool, machine, "workhost").await?;
    let project = seed_project(pool, "/srv/project-work-route").await?;
    let lessons: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO memory.lessons (project_id, kind_id, text, stage_id, source_id, created_at)
         SELECT $1, k.id, 'waiting ' || n, st.id, src.id, now() - make_interval(mins => n)
           FROM generate_series(10, 12) n, memory.lesson_kinds k, memory.lesson_stages st,
                memory.lesson_sources src
          WHERE k.code = 'convention' AND st.code = 'raw' AND src.code = 'operator'
         RETURNING id",
    )
    .bind(project)
    .fetch_all(pool)
    .await?;
    sqlx::query(
        "INSERT INTO state.project_work
             (project_id, purpose, attempts, waits, refused, unanswered, last_error, last_result,
              last_completed_at, machine_uuid, fence, expires_at)
         VALUES ($1, 'raw_to_daily', 2, 3,
                 jsonb_build_array(jsonb_build_object('lesson_id', $3::bigint, 'revision', 1,
                     'attempts', 8, 'retry_at', NULL, 'error', 'HTTP 422')),
                 jsonb_build_array(jsonb_build_object('lesson_id', $4::bigint, 'tried_at', now(),
                     'error', 'HTTP 503')),
                 'HTTP 503', 'promoted 4, refused 1', now(), $2, 7, now() + interval '4 minutes')",
    )
    .bind(project)
    .bind(machine)
    .bind(lessons[0])
    .bind(lessons[1])
    .execute(pool)
    .await?;

    let (status, body) = get(&served.base, &format!("/api/projects/{project}/state")).await?;
    served.server.abort();
    served.db.cleanup().await?;

    assert_eq!(status, StatusCode::OK);
    assert_eq!(body["work"].as_array().map(Vec::len), Some(1));
    let work = &body["work"][0];
    assert_eq!(work["purpose"], "raw_to_daily");
    assert_eq!(work["lessons_waiting"], 3);
    assert!(work["waiting_since"].is_string() && work["due_at"].is_string());
    assert_eq!((&work["attempts"], &work["waits"]), (&2.into(), &3.into()));
    assert_eq!(work["last_error"], "HTTP 503");
    assert_eq!(work["last_result"], "promoted 4, refused 1");
    assert_eq!(work["holder_uuid"], machine.to_string());
    assert_eq!(work["holder_name"], "workhost");
    assert!(work["held_until"].is_string());
    assert_eq!(work["refused"][0]["lesson_id"], lessons[0]);
    assert_eq!(work["refused"][0]["error"], "HTTP 422");
    assert_eq!(work["unanswered"][0]["lesson_id"], lessons[1]);
    Ok(())
}
