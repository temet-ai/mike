use super::*;

const NOT_OPTIONAL: [(&str, &str); 9] = [
    (
        "a preference",
        "UPDATE memory.lessons SET kind_id = (SELECT id FROM memory.lesson_kinds WHERE code = 'preference')
          WHERE id = $1",
    ),
    (
        "from a directive",
        "UPDATE memory.lessons SET source_id = (SELECT id FROM memory.lesson_sources WHERE code = 'directive')
          WHERE id = $1",
    ),
    (
        "nobody knows who wrote it",
        "UPDATE memory.lessons SET source_id = (SELECT id FROM memory.lesson_sources WHERE code = 'operator')
          WHERE id = $1",
    ),
    (
        "in the rules file",
        "INSERT INTO memory.lesson_routes (lesson_id, project_id, route, revision)
         SELECT id, project_id, 'standing', 1 FROM memory.lessons WHERE id = $1",
    ),
    (
        "covered by a document",
        "INSERT INTO memory.lesson_routes (lesson_id, project_id, route, covered_by, revision)
         SELECT id, project_id, 'covered', 'AGENTS.md', 1 FROM memory.lessons WHERE id = $1",
    ),
    (
        "shared",
        "UPDATE memory.lessons SET topic = 'shared:pushing' WHERE id = $1",
    ),
    (
        "expired",
        "UPDATE memory.lessons SET expires_at = now() WHERE id = $1",
    ),
    (
        "not accepted",
        "UPDATE memory.lessons SET stage_id = 1 WHERE id = $1",
    ),
    (
        "reworded since",
        "UPDATE memory.lessons SET text = 'Run `scripts/check`.' WHERE id = $1",
    ),
];

#[tokio::test]
async fn read_leaves_out_lessons_that_are_no_optional_local_hint() -> anyhow::Result<()> {
    let f = worked().await?;
    let mut left_out = Vec::new();
    for (why, sql) in NOT_OPTIONAL {
        let lesson = draw(&f, PROVEN, false, json!({})).await?;
        change(&f, sql, lesson).await?;
        left_out.push((why, lesson));
    }
    for text in [
        "Never push before `scripts/check`.",
        "Don\u{2019}t push before `scripts/check`.",
        "Once he approves, run `scripts/check`.",
    ] {
        let lesson = lesson(&f, text).await?;
        let item = supply(&f, PROVEN, lesson, text).await?;
        receipt(&f, item, "used", "scripts/check").await?;
        left_out.push((text, lesson));
    }
    let kept = draw(&f, PROVEN, false, json!({})).await?;
    let found = found(&f).await?;
    assert_eq!(only(&found, kept), Some((Basis::Withheld, Outcome::Did)));
    for (why, lesson) in left_out {
        assert_eq!(found.get(&lesson), None, "{why}");
    }
    Ok(())
}

#[tokio::test]
async fn read_names_the_receiving_model_and_the_work_within_its_window() -> anyhow::Result<()> {
    let f = worked().await?;
    let start = Utc::now();
    let lesson = draw(&f, PROVEN, false, json!({})).await?;
    change(
        &f,
        "UPDATE sessions.sessions s SET launched_for = '{\"issue\": \"Example/Repo#7\"}'
           FROM requests.requests r WHERE r.id = $1 AND s.id = r.session_id",
        f.requests[PROVEN],
    )
    .await?;
    let until = soon();
    let seen_now = seen(&f, until).await?;
    let [one] = seen_now.as_slice() else {
        anyhow::bail!("expected one observation, got {seen_now:?}");
    };
    assert_eq!(
        (
            one.lesson_id,
            one.revision,
            one.text.as_str(),
            one.kind.as_str()
        ),
        (lesson, 1, TEXT, "correction")
    );
    assert_eq!(one.model, "example-model-9");
    assert_eq!(one.family, "issue:example/repo#7");
    assert!(one.at >= start && one.at < until);

    let too_late = one.at + Duration::days(31);
    assert!(seen(&f, one.at).await?.is_empty(), "known only after it");
    assert!(seen(&f, too_late).await?.is_empty(), "too old");

    change(
        &f,
        "UPDATE requests.requests r
            SET model = 'example-model-8', operator_turn_id = first.operator_turn_id
           FROM requests.requests first
          WHERE first.id = $1 AND r.session_id = first.session_id
            AND r.id = (SELECT max(id) FROM requests.requests WHERE session_id = first.session_id)",
        f.requests[PROVEN],
    )
    .await?;
    assert!(seen(&f, until).await?.is_empty(), "two models did it");
    sqlx::query("UPDATE requests.requests SET model = 'opus' WHERE id = ANY($1)")
        .bind(&f.requests)
        .execute(f.handle.pool())
        .await?;
    assert!(seen(&f, until).await?.is_empty(), "an alias is no model");
    Ok(())
}

#[tokio::test]
async fn correction_after_a_hint_in_a_continuation_restores_delivery() -> anyhow::Result<()> {
    let f = worked().await?;
    let text = "When refining a ticket, name the files it touches.";
    let hint = lesson(&f, text).await?;
    change(
        &f,
        "UPDATE memory.lessons SET source_id=(SELECT id FROM memory.lesson_sources WHERE code='judge'),
                audience='any' WHERE id=$1",
        hint,
    ).await?;
    sqlx::query("UPDATE sessions.sessions SET kind='stage' WHERE session_uuid=$1")
        .bind(f.session)
        .execute(f.handle.pool())
        .await?;
    sqlx::query(
        "WITH launch AS (
            UPDATE memory.operator_turns SET opened_by='launcher', user_prompt=$3
             WHERE start_request_id=$1 RETURNING id
         ), reply AS (
            UPDATE memory.operator_turns SET closed_at=now()+interval '1 minute',
                   reaction='corrected',outcome_projected_at=now()
             WHERE start_request_id=$2 RETURNING id
         )
         UPDATE memory.turn_facts SET reply_window_segment_ids=ARRAY[reply.id]
           FROM launch,reply WHERE operator_turn_id=launch.id",
    )
    .bind(f.requests[PROVEN])
    .bind(f.requests[UNCHECKED])
    .bind("Work on app#27: Fix a lamp.\nYou are the author of app#27. Its refiner, reviewer and arbiter are the other agents of this issue.")
    .execute(f.handle.pool())
    .await?;
    let item = supply(&f, UNCHECKED, hint, text).await?;
    receipt(&f, item, "already_doing", "scripts/check").await?;
    let until = soon();
    let rows = seen(&f, until).await?;
    let row = rows
        .iter()
        .find(|r| r.lesson_id == hint && r.cohort.ends_with("/role/author"))
        .ok_or_else(|| anyhow::anyhow!("missing role observation {rows:?}"))?;
    assert_eq!(
        (row.basis, row.outcome),
        (Basis::OtherGiven, Outcome::Missed)
    );
    let report = crate::model_need::policy::assess(vec![row.clone()], until);
    assert!(matches!(&report[..], [(r, None)] if r.action == "restore"));
    Ok(())
}
