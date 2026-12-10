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

    assert_eq!(status, StatusCode::OK, "{body}");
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
