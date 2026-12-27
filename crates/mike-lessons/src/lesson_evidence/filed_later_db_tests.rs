use super::*;
use crate::lesson_evidence::filings::RULE;
use crate::store::persistence::test_support::{TestDb, seed_machine};

const LOCATED: &str = "WITH made AS (
        INSERT INTO projects.projects (project_path, display_name, first_seen, last_seen)
        SELECT root, root, now(), now() FROM unnest($1::text[]) AS r (root)
        RETURNING id, project_path),
    located AS (
        INSERT INTO projects.locations (project_id, machine_uuid, root_path)
        SELECT id, $2, project_path FROM made)
    SELECT id FROM made ORDER BY project_path";
const PROPOSED: &str = "WITH lesson AS (
        INSERT INTO memory.lessons (project_id, kind_id, text, stage_id, source_id)
        SELECT $1, k.id, $2, 2, s.id FROM memory.lesson_kinds k, memory.lesson_sources s
         WHERE k.code = 'convention' AND s.code = 'judge' RETURNING id)
    INSERT INTO memory.lesson_placement_reviews (lesson_id, decision, decided_at)
    SELECT id, 'accepted', now() - interval '1 hour' FROM lesson";

fn asked(project_id: i64, text: String) -> AskedPlacement {
    AskedPlacement {
        variant: relate_pick::RELATE_SET.to_owned(),
        axis: "home".to_owned(),
        item_key: "proposal:turn:4".to_owned(),
        project_id,
        group_key: "session:9".to_owned(),
        session_id: None,
        decided_at: Utc::now(),
        incumbent: None,
        features: json!({}),
        text,
    }
}

fn filed(file: String) -> Filed {
    Filed {
        home: RULE,
        file,
        text: String::new(),
        alone: true,
        edit: 1,
        session_id: 5,
        group_key: "session:5".to_owned(),
        at: Utc::now(),
    }
}

#[tokio::test]
async fn places_names_the_project_and_path_of_each_file_and_what_mike_had_proposed()
-> anyhow::Result<()> {
    let Some(server) = TestDb::bootstrap().await? else {
        eprintln!("MIKE_TEST_ADMIN_URL unset; skipping");
        return Ok(());
    };
    let db = server.acquire().await?;
    let persist = db.persist().await?;
    let id = uuid::Uuid::new_v4();
    let machine = seed_machine(persist.pool(), id).await?;
    let roots = vec![format!("/{id}/one"), format!("/{id}/one/inside")];
    let projects: Vec<i64> = sqlx::query_scalar(LOCATED)
        .bind(roots)
        .bind(machine)
        .fetch_all(persist.pool())
        .await?;
    let proposed = asked(projects[0], format!("Tag the image of {id} first."));
    sqlx::query(PROPOSED)
        .bind(projects[0])
        .bind(&proposed.text)
        .execute(persist.pool())
        .await?;
    let other = asked(projects[0], format!("Sweep the folder of {id} at night."));

    let in_memory = format!("/home/u/.claude/projects/-{id}-one/memory/tags.md");
    let files = [
        format!("/{id}/one/.claude/rules/db.md"),
        format!("/{id}/one/inside/.claude/rules/db.md"),
        in_memory,
        "/home/u/.claude/CLAUDE.md".to_owned(),
    ]
    .map(filed);
    let mut said: Vec<(usize, &AskedPlacement, &Filed)> =
        files.iter().map(|file| (0, &other, file)).collect();
    said.push((1, &proposed, &files[0]));
    let found: Vec<(i64, i64, String, bool)> = places(&persist, &said)
        .await?
        .into_iter()
        .map(|p| (p.n, p.project_id, p.within, p.told))
        .collect();
    let rules = ".claude/rules/db.md".to_owned();
    assert_eq!(
        found,
        [
            (1, projects[0], rules.clone(), false),
            (2, projects[1], rules.clone(), false),
            (3, projects[0], "tags.md".to_owned(), false),
            (5, projects[0], rules, true),
        ],
        "the file of every project belongs to none"
    );
    db.cleanup().await
}
