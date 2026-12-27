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
    let cases = [(); NOT_OPTIONAL.len() + 1].map(|()| held(PROVEN, json!({})));
    let drawn = draws(&f, &cases).await?;
    let [kept, changed @ ..] = drawn.as_slice() else {
        anyhow::bail!("no lesson was drawn");
    };
    let mut left_out = Vec::new();
    for ((why, sql), lesson) in NOT_OPTIONAL.into_iter().zip(changed) {
        change(&f, sql, *lesson).await?;
        left_out.push((why, *lesson));
    }
    let banned = [
        "Never push before `scripts/check`.",
        "Don\u{2019}t push before `scripts/check`.",
        "Once he approves, run `scripts/check`.",
    ];
    let mut used = Vec::new();
    for (text, lesson) in banned.into_iter().zip(lessons(&f, &banned).await?) {
        used.push(Given {
            turn: PROVEN,
            lesson,
            text,
            says: "used",
            action: "scripts/check",
        });
        left_out.push((text, lesson));
    }
    receipts(&f, &used).await?;
    assert_eq!(left_out.len(), NOT_OPTIONAL.len() + banned.len());

    let found = found(&f).await?;
    assert_eq!(only(&found, *kept), Some((Basis::Withheld, Outcome::Did)));
    for (why, lesson) in left_out {
        assert_eq!(found.get(&lesson), None, "{why}");
    }
    Ok(())
}

type Wanted = Option<(Basis, Outcome)>;

struct FileCase {
    why: String,
    draw: Drawn,
    beside: Option<(Option<&'static str>, &'static str)>,
    unknown: Wanted,
    known: Wanted,
}

fn file_cases(session: usize) -> Vec<FileCase> {
    let (proven, failed) = (turn_in(session, PROVEN), turn_in(session, FAILED));
    let unaided = Some((Basis::Withheld, Outcome::Did));
    let missed = Some((Basis::Withheld, Outcome::Missed));
    let failure = Some((Basis::CheckedAbsent, Outcome::Missed));
    let given = Some((Basis::CheckedGiven, Outcome::Did));
    let absent = Some((Basis::CheckedAbsent, Outcome::Did));
    let in_memory = Some((Some("memory"), STANDING_FILE));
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
        cases.push(FileCase {
            why: format!("{home:?} beside {file}"),
            draw: held(proven, json!({})),
            beside: Some((home, file)),
            unknown: None,
            known,
        });
    }
    for (why, draw, beside, unknown, known) in [
        (
            "held task",
            compared(proven, false, false),
            in_memory,
            None,
            absent,
        ),
        (
            "sent task",
            compared(proven, true, false),
            in_memory,
            None,
            given,
        ),
        (
            "failed task",
            compared(failed, false, false),
            in_memory,
            failure,
            failure,
        ),
        (
            "held, missed",
            held(proven, not_done.clone()),
            in_memory,
            missed,
            missed,
        ),
        (
            "names no file",
            held(proven, json!({})),
            None,
            unaided,
            unaided,
        ),
    ] {
        cases.push(FileCase {
            why: why.to_owned(),
            draw,
            beside,
            unknown,
            known,
        });
    }
    for (why, script, mut seen, result) in [
        ("file holds it", "lint", json!({}), None),
        ("file holds a copy", "format", json!({}), None),
        ("file holds its words", "types", json!({}), None),
        ("file holds it, missed", "links", not_done, missed),
    ] {
        seen["text"] = json!(format!("Run `scripts/{script}`."));
        cases.push(FileCase {
            why: why.to_owned(),
            draw: held(proven, seen),
            beside: in_memory,
            unknown: result,
            known: result,
        });
    }
    cases
}

#[tokio::test]
async fn read_lesson_that_names_a_file_needs_a_record_of_it_for_a_success_without_it()
-> anyhow::Result<()> {
    let f = worked_in(2).await?;
    let [without_a_record, with_a_record] = [0, 1];
    let mut carried = Vec::new();
    let mut expected = Vec::new();
    for session in [without_a_record, with_a_record] {
        let recorded = session == with_a_record;
        let (mut cases, mut wanted, mut places) = (Vec::new(), Vec::new(), Vec::new());
        for case in file_cases(session) {
            let result = if recorded { case.known } else { case.unknown };
            cases.push(case.draw);
            places.push(case.beside);
            wanted.push((format!("{}, recorded: {recorded}", case.why), result));
        }
        let drawn = draws(&f, &cases).await?;
        let ordinary = lessons(&f, &[TEXT]).await?[0];
        let receipt = settled(turn_in(session, PROVEN), ordinary, "no_checkable_action");
        receipts(&f, &[receipt]).await?;

        let mut beside = vec![(ordinary, Some("memory"), STANDING_FILE)];
        for (lesson, place) in drawn.iter().zip(places) {
            beside.extend(place.map(|(home, file)| (*lesson, home, file)));
        }
        placed(&f, &beside).await?;
        let checked = Some((Basis::Checked, Outcome::Did));
        expected.push((
            format!("ordinary receipt, recorded: {recorded}"),
            ordinary,
            checked,
        ));

        let [.., lint, format, _types, links] = drawn[..] else {
            anyhow::bail!("expected four carried lessons, got {drawn:?}");
        };
        let copy = copy_of(&f, format, "Tidy up before a push.").await?;
        if recorded {
            let words = lessons(&f, &["First,  run\n`Scripts/Types`. Then push."]).await?[0];
            carried.extend([lint, copy, words, links]);
        }
        for ((why, result), lesson) in wanted.into_iter().zip(drawn) {
            expected.push((why, lesson, result));
        }
    }
    rules_file(&f, turn_in(with_a_record, PROVEN), &carried).await?;

    let found = found(&f).await?;
    assert_eq!(
        expected.len(),
        32,
        "sixteen cases, with and without a record"
    );
    for (why, lesson, wanted) in expected {
        assert_eq!(only(&found, lesson), wanted, "{why}");
    }
    Ok(())
}

#[tokio::test]
async fn read_names_the_receiving_model_and_the_work_within_its_window() -> anyhow::Result<()> {
    let f = worked_in(3).await?;
    let [first, mixed, aliased] = [0, 1, 2].map(|session| turn_in(session, PROVEN));
    let start = Utc::now();
    let until = soon();
    let cases = [
        held(first, json!({})),
        held_at(first, until),
        held_at(first, until - Duration::days(31)),
        held(mixed, json!({})),
        held(aliased, json!({})),
    ];
    let drawn = draws(&f, &cases).await?;
    let [lesson, after, too_old, two_models, alias] = drawn[..] else {
        anyhow::bail!("expected five lessons, got {drawn:?}");
    };
    change(
        &f,
        "UPDATE sessions.sessions s SET launched_for = '{\"issue\": \"Example/Repo#7\"}'
           FROM requests.requests r WHERE r.id = $1 AND s.id = r.session_id",
        f.requests[first],
    )
    .await?;
    for turn in [mixed, aliased] {
        change(
            &f,
            "UPDATE requests.requests r
                SET model = 'example-model-8', operator_turn_id = first.operator_turn_id
               FROM requests.requests first
              WHERE first.id = $1 AND r.session_id = first.session_id
                AND r.id = (SELECT max(id) FROM requests.requests WHERE session_id = first.session_id)",
            f.requests[turn],
        )
        .await?;
    }
    sqlx::query("UPDATE requests.requests SET model = 'opus' WHERE id = ANY($1)")
        .bind(&f.requests[aliased..])
        .execute(f.handle.pool())
        .await?;

    let seen = seen(&f, until).await?;
    for (why, left_out) in [
        ("known only after it", after),
        ("too old", too_old),
        ("two models did it", two_models),
        ("an alias is no model", alias),
    ] {
        assert!(seen.iter().all(|one| one.lesson_id != left_out), "{why}");
    }
    let [one] = seen.as_slice() else {
        anyhow::bail!("expected one observation, got {seen:?}");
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
    Ok(())
}

#[tokio::test]
async fn correction_after_a_hint_in_a_continuation_restores_delivery() -> anyhow::Result<()> {
    let f = worked().await?;
    let text = "When refining a ticket, name the files it touches.";
    let hints = lessons(&f, &[text, text]).await?;
    let [hint, beside_the_file] = hints[..] else {
        anyhow::bail!("expected two lessons, got {hints:?}");
    };
    sqlx::query(
        "UPDATE memory.lessons SET source_id=(SELECT id FROM memory.lesson_sources WHERE code='judge'),
                audience='any' WHERE id = ANY($1)",
    )
    .bind(&hints)
    .execute(f.handle.pool())
    .await?;
    placed(&f, &[(beside_the_file, Some("memory"), STANDING_FILE)]).await?;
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
    let given = [hint, beside_the_file].map(|lesson| Given {
        turn: UNCHECKED,
        lesson,
        text,
        says: "already_doing",
        action: "scripts/check",
    });
    receipts(&f, &given).await?;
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
    assert!(
        rows.iter()
            .all(|r| r.lesson_id == hint || !r.cohort.contains("/role/")),
        "a lesson beside the rules file is only compared by draws: {rows:?}"
    );
    Ok(())
}
