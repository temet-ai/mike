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

pub(super) async fn placed(
    f: &Fixture,
    lesson: i64,
    home: Option<&str>,
    file: &str,
) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE memory.lessons
            SET placement_id = (SELECT id FROM memory.lesson_placements WHERE code = $2),
                placed_at = CASE WHEN $2::text IS NOT NULL THEN now() END,
                placement_covered_by = $3
          WHERE id = $1",
    )
    .bind(lesson)
    .bind(home)
    .bind(file)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

pub(super) async fn rules_file(f: &Fixture, turn: usize, lessons: &[i64]) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO memory.standing_lessons_seen AS seen
                (session_id, first_request_id, lesson_ids, seen_at)
         SELECT session_id, id, $2, now() - interval '20 minutes'
           FROM requests.requests WHERE id = $1
             ON CONFLICT (session_id) DO UPDATE
            SET first_request_id = EXCLUDED.first_request_id, lesson_ids = EXCLUDED.lesson_ids",
    )
    .bind(f.requests[turn])
    .bind(lessons)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

#[tokio::test]
async fn read_lesson_that_names_a_file_needs_a_record_of_it_for_a_success_without_it()
-> anyhow::Result<()> {
    let f = worked().await?;
    let unaided = Some((Basis::Withheld, Outcome::Did));
    let missed = Some((Basis::Withheld, Outcome::Missed));
    let failed = Some((Basis::CheckedAbsent, Outcome::Missed));
    let not_done = json!({"did": false});
    let mut cases = Vec::new();
    for (home, file, known) in [
        (Some("memory"), STANDING_FILE, unaided),
        (Some("skill"), STANDING_FILE, unaided),
        (Some("nowhere"), STANDING_FILE, None),
        (None, STANDING_FILE, None),
        (Some("memory"), "feedback-checks.md", None),
        (Some("rule"), ".claude/rules/checks.md", None),
    ] {
        let lesson = draw(&f, PROVEN, false, json!({})).await?;
        placed(&f, lesson, home, file).await?;
        cases.push((format!("{home:?} beside {file}"), lesson, None, known));
    }
    let given = Some((Basis::CheckedGiven, Outcome::Did));
    let absent = Some((Basis::CheckedAbsent, Outcome::Did));
    let held_task = compared(&f, PROVEN, false, false).await?;
    let sent_task = compared(&f, PROVEN, true, false).await?;
    let failed_task = compared(&f, FAILED, false, false).await?;
    let not_carried_out = draw(&f, PROVEN, false, not_done.clone()).await?;
    let (ordinary, _) = settled(&f, PROVEN, "no_checkable_action").await?;
    let checked = Some((Basis::Checked, Outcome::Did));
    for (why, lesson, unknown, known) in [
        ("held task", held_task, None, absent),
        ("sent task", sent_task, None, given),
        ("failed task", failed_task, failed, failed),
        ("held, missed", not_carried_out, missed, missed),
        ("ordinary receipt", ordinary, checked, checked),
    ] {
        placed(&f, lesson, Some("memory"), STANDING_FILE).await?;
        cases.push((why.to_owned(), lesson, unknown, known));
    }
    let unnamed = draw(&f, PROVEN, false, json!({})).await?;
    cases.push(("names no file".to_owned(), unnamed, unaided, unaided));
    let mut carried = Vec::new();
    for (why, script, mut seen, result) in [
        ("file holds it", "lint", json!({}), None),
        ("file holds a copy", "format", json!({}), None),
        ("file holds its words", "types", json!({}), None),
        ("file holds it, missed", "links", not_done, missed),
    ] {
        seen["text"] = json!(format!("Run `scripts/{script}`."));
        let lesson = draw(&f, PROVEN, false, seen).await?;
        placed(&f, lesson, Some("memory"), STANDING_FILE).await?;
        cases.push((why.to_owned(), lesson, result, result));
        carried.push(match script {
            "format" => copy_of(&f, lesson, "Tidy up before a push.").await?,
            "types" => self::lesson(&f, "First,  run\n`Scripts/Types`. Then push.").await?,
            _ => lesson,
        });
    }

    let without_a_record = found(&f).await?;
    rules_file(&f, PROVEN, &carried).await?;
    let with_a_record = found(&f).await?;
    for (why, lesson, unknown, known) in cases {
        assert_eq!(only(&without_a_record, lesson), unknown, "{why}, no record");
        assert_eq!(only(&with_a_record, lesson), known, "{why}, recorded");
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

    placed(&f, hint, Some("memory"), STANDING_FILE).await?;
    let rows = seen(&f, until).await?;
    assert!(
        !rows.iter().any(|r| r.cohort.contains("/role/")),
        "a lesson beside the rules file is only compared by draws: {rows:?}"
    );
    Ok(())
}
