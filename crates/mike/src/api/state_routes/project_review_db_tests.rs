use chrono::{DateTime, Duration, SubsecRound as _, Utc};
use reqwest::StatusCode;
use serde_json::{Value, json};
use uuid::Uuid;

use super::db_tests::{Served, get, serve};
use super::project_reviews::{PAGE_CHARS, ReviewEntry, ReviewPage};
use crate::project_review::assessment::{
    Assessment, Change, Decision, Finding, Key, LessonEntry, MAX_NEW,
};
use crate::store::persistence::test_support::seed_project;

const ROUTE: &str = "/api/state/project-reviews";

fn finding(text: &str) -> Finding {
    Finding::new(text, &format!("{text} in full"))
}

fn kept(id: i64) -> LessonEntry {
    LessonEntry {
        id,
        revision: 1,
        version: 0,
        decision: Decision::Keep,
        counts: [12, 1, 0, 0, 11].into(),
        evidence: vec![3],
        replacement: None,
        note: None,
    }
}

struct Project {
    id: i64,
    work: i64,
    lesson: i64,
}

async fn reviewed_project(served: &Served, name: &str) -> anyhow::Result<Project> {
    let pool = served.persist.pool();
    let id = seed_project(pool, name).await?;
    let work = sqlx::query_scalar(
        "INSERT INTO state.project_work (project_id, purpose, read_judged_at, read_item_id)
         VALUES ($1, 'memory_review', now() - interval '3 days', 17) RETURNING id",
    )
    .bind(id)
    .fetch_one(pool)
    .await?;
    let texts = [format!("A lesson of {name}")];
    let lesson =
        crate::project_review::test_support::lessons(&served.persist, id, &texts).await?[0];
    Ok(Project { id, work, lesson })
}

async fn save(
    served: &Served,
    project: &Project,
    body: &Assessment,
    at: DateTime<Utc>,
) -> anyhow::Result<i64> {
    Ok(sqlx::query_scalar(
        "INSERT INTO state.actor_checkpoints
             (project_work_id, version, input_done, fence, rubric, model, body, created_at)
         VALUES ($1, $2, false, 1, 'r', 'test-model', $3, $4) RETURNING id",
    )
    .bind(project.work)
    .bind(body.version)
    .bind(serde_json::to_value(body)?)
    .bind(at)
    .fetch_one(served.persist.pool())
    .await?)
}

async fn note(served: &Served, project: i64, data: Value) -> anyhow::Result<()> {
    let session: i64 = sqlx::query_scalar(
        "INSERT INTO sessions.sessions (session_uuid, project_id, first_seen, last_seen)
         VALUES ($1, $2, now(), now()) RETURNING id",
    )
    .bind(Uuid::new_v4())
    .bind(project)
    .fetch_one(served.persist.pool())
    .await?;
    sqlx::query(
        "INSERT INTO workspace.session_notes (session_id, kind, title, tags, data)
         VALUES ($1, 'reading', 'Memory review', ARRAY['memory-review'], $2)",
    )
    .bind(session)
    .bind(data)
    .execute(served.persist.pool())
    .await?;
    Ok(())
}

async fn every_page(base: &str) -> anyhow::Result<Vec<ReviewPage>> {
    let mut pages: Vec<ReviewPage> = Vec::new();
    let mut path = ROUTE.to_owned();
    loop {
        let response = reqwest::get(format!("{base}{path}")).await?;
        anyhow::ensure!(response.status() == StatusCode::OK, "{}", response.status());
        let text = response.text().await?;
        assert!(text.chars().count() <= PAGE_CHARS);
        let page: ReviewPage = serde_json::from_str(&text)?;
        let next = page.next.clone();
        pages.push(page);
        match next {
            Some(cursor) => path = format!("{ROUTE}?cursor={cursor}"),
            None => return Ok(pages),
        }
    }
}

async fn open_five_questions(
    served: &Served,
    project: &Project,
    checkpoint: i64,
) -> anyhow::Result<()> {
    sqlx::query(
        "INSERT INTO state.project_review_questions
             (project_work_id, lesson_id, lesson_revision, question, waits_for, opened_by)
         SELECT $1, $2, 1, repeat('\"', 110), repeat('\"', 50), $3 FROM generate_series(1, 5)",
    )
    .bind(project.work)
    .bind(project.lesson)
    .bind(checkpoint)
    .execute(served.persist.pool())
    .await?;
    Ok(())
}

fn greatest() -> Assessment {
    let quoted = |n: usize| Finding::new(&format!("{n}{}", "\"".repeat(200)), &"\\\"".repeat(200));
    Assessment::default().next(Change {
        lessons: (0..MAX_NEW as i64).map(|n| kept(10_000_000 + n)).collect(),
        findings: (0..10).map(quoted).collect(),
        ..Change::default()
    })
}

struct Reviews {
    docs: Project,
    noted: DateTime<Utc>,
    second: i64,
}

async fn seed_reviews(served: &Served) -> anyhow::Result<Reviews> {
    let docs = reviewed_project(served, "/reviews/docs").await?;
    let wide = reviewed_project(served, "/reviews/wide").await?;
    let now = Utc::now().trunc_subsecs(0);
    let noted = now - Duration::hours(20);
    let first = Assessment::default().next(Change {
        lessons: vec![kept(docs.lesson)],
        findings: vec![finding("FIRST")],
        ..Change::default()
    });
    let second = first.next(Change {
        position: Some(Key {
            judged_at: now - Duration::days(3),
            item_id: 17,
        }),
        standing: vec![1],
        findings: vec![finding("SECOND")],
        ..Change::default()
    });
    let third = second.next(Change {
        lessons: vec![kept(docs.lesson)],
        standing: vec![1, 2],
        findings: vec![finding("THIRD")],
        ..Change::default()
    });
    save(served, &docs, &first, noted - Duration::seconds(1)).await?;
    let second = save(served, &docs, &second, noted).await?;
    let wide_body = greatest();
    for version in 1..=3 {
        let body = Assessment {
            version,
            lessons: wide_body
                .lessons
                .iter()
                .map(|entry| LessonEntry {
                    version,
                    ..entry.clone()
                })
                .collect(),
            findings: wide_body
                .findings
                .iter()
                .map(|f| Finding {
                    version,
                    ..f.clone()
                })
                .collect(),
            ..wide_body.clone()
        };
        let saved = save(served, &wide, &body, now - Duration::hours(10)).await?;
        open_five_questions(served, &wide, saved).await?;
    }
    save(served, &docs, &third, now - Duration::hours(5)).await?;
    note(served, docs.id, json!({"project_reviews_until": noted})).await?;
    note(served, docs.id, json!({"searches": 4})).await?;
    note(
        served,
        docs.id,
        json!({"project_reviews_until": "yesterday"}),
    )
    .await?;
    note(
        served,
        docs.id,
        json!({"project_reviews_until": now + Duration::days(1)}),
    )
    .await?;
    Ok(Reviews {
        docs,
        noted,
        second,
    })
}

async fn assert_the_state_shows_the_last_review(
    served: &Served,
    reviews: &Reviews,
) -> anyhow::Result<()> {
    let docs = &reviews.docs;
    crate::project_review::test_support::judge(
        &served.persist,
        crate::project_review::test_support::Judged {
            project: docs.id,
            lesson: docs.lesson,
            label: "ignored",
            sessions: 3,
            minutes_ago: 60,
        },
    )
    .await?;
    sqlx::query(
        "INSERT INTO state.project_review_questions
             (project_work_id, lesson_id, lesson_revision, question, waits_for, last_shown_by)
         SELECT $1, $2, 1, 'Question ' || n, 'more', CASE WHEN n = 1 THEN $3::bigint END
           FROM generate_series(1, 12) n",
    )
    .bind(docs.work)
    .bind(docs.lesson)
    .bind(reviews.second)
    .execute(served.persist.pool())
    .await?;
    let (status, body) = get(&served.base, &format!("/api/projects/{}/state", docs.id)).await?;
    assert_eq!(status, StatusCode::OK);
    let review = &body["review"];
    assert_eq!(review["version"], 3);
    assert!(review["reviewed_at"].is_string() && review["read_through"].is_string());
    assert_eq!(review["read_through_item"], 17);
    assert_eq!(review["decisions"][0]["lesson_id"], docs.lesson);
    assert_eq!(review["decisions"][0]["decision"], "keep");
    assert_eq!(review["decisions"][0]["sessions_in_14_days"]["judged"], 12);
    assert_eq!(review["findings"].as_array().map(Vec::len), Some(3));
    assert_eq!(review["findings"][2]["detail"], "THIRD in full");
    assert_eq!(review["verdicts_waiting"], 3);
    assert!(review["oldest_waiting"].is_string());
    assert_eq!(review["questions"].as_array().map(Vec::len), Some(12));
    assert_eq!(review["questions"][0]["last_asked_in_version"], 2);
    assert!(review["questions"][1]["last_asked_at"].is_null());
    Ok(())
}

#[tokio::test]
async fn project_state_shows_its_last_review() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let reviews = seed_reviews(&served).await?;
    let docs = &reviews.docs;

    let first: ReviewPage = reqwest::get(format!("{}{ROUTE}", served.base))
        .await?
        .json()
        .await?;
    let late = Assessment::default().next(Change {
        findings: vec![finding("LATE")],
        ..Change::default()
    });
    let meanwhile = reviewed_project(&served, "/reviews/meanwhile").await?;
    let between = save(
        &served,
        &meanwhile,
        &late,
        first.until + Duration::seconds(1),
    )
    .await?;
    let pages = every_page(&served.base).await?;
    assert!(pages.len() >= 3, "{} pages", pages.len());
    assert!(
        pages
            .iter()
            .all(|p| p.since == reviews.noted && p.until < Utc::now())
    );
    let entries: Vec<(usize, &ReviewEntry)> = pages
        .iter()
        .enumerate()
        .flat_map(|(n, page)| page.entries.iter().map(move |entry| (n, entry)))
        .collect();
    let of_docs: Vec<_> = entries
        .iter()
        .filter(|(_, e)| e.project_id == docs.id)
        .collect();
    assert_eq!(of_docs.len(), 2);
    let points = |e: &ReviewEntry| {
        e.findings
            .iter()
            .map(|f| f.point.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(
        (of_docs[0].1.version, points(of_docs[0].1)),
        (2, vec!["SECOND".to_owned()])
    );
    assert_eq!(
        (of_docs[1].1.version, points(of_docs[1].1)),
        (3, vec!["THIRD".to_owned()])
    );
    assert_eq!(of_docs[1].1.findings_standing, 2);
    assert_eq!(of_docs[1].1.kept, [docs.lesson]);
    assert!(of_docs[0].0 < of_docs[1].0, "they are on different pages");
    let wide: Vec<_> = entries
        .iter()
        .filter(|(_, e)| e.project.ends_with("wide"))
        .collect();
    assert_eq!(
        wide.iter().map(|(_, e)| e.version).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert!(
        wide[0].0 < wide[1].0,
        "one created_at on either side of a cut"
    );
    for (_, entry) in wide {
        assert_eq!((entry.findings.len(), entry.questions.len()), (10, 5));
        assert_eq!(entry.kept.len(), MAX_NEW);
        assert!(serde_json::to_string(entry)?.chars().count() <= 6_000);
    }

    let cursor = first.next.clone().unwrap_or_default();
    let rest = reqwest::get(format!("{}{ROUTE}?cursor={cursor}", served.base)).await?;
    assert!(!rest.text().await?.contains("LATE"), "the window was fixed");
    sqlx::query("UPDATE state.actor_checkpoints SET created_at = $2 WHERE id = $1")
        .bind(between)
        .bind(first.until - Duration::seconds(1))
        .execute(served.persist.pool())
        .await?;
    note(
        &served,
        docs.id,
        json!({"project_reviews_until": first.until - Duration::seconds(2)}),
    )
    .await?;
    let next_day = every_page(&served.base).await?;
    let later: Vec<_> = next_day
        .iter()
        .flat_map(|p| &p.entries)
        .map(points)
        .collect();
    assert_eq!(later, [["LATE"]]);
    let (malformed, _) = get(&served.base, &format!("{ROUTE}?cursor=1.2.x")).await?;
    assert_eq!(malformed, StatusCode::BAD_REQUEST);

    assert_the_state_shows_the_last_review(&served, &reviews).await?;
    served.server.abort();
    served.db.cleanup().await
}

#[test]
fn the_pages_the_script_test_serves_are_pages_of_this_route() -> serde_json::Result<()> {
    for text in [
        include_str!("../../../../../scripts/tests/memory_review/page-1.json"),
        include_str!("../../../../../scripts/tests/memory_review/page-2.json"),
        include_str!("../../../../../scripts/tests/memory_review/page-old.json"),
    ] {
        let page: ReviewPage = serde_json::from_str(text)?;
        assert_eq!(
            serde_json::to_value(&page)?,
            serde_json::from_str::<Value>(text)?
        );
    }
    Ok(())
}
