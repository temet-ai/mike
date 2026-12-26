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
const TAKEN_OUT: i64 = 20_000_000;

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
        joined_with: None,
        note: None,
        prompt_only: false,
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
        lessons: vec![kept(docs.lesson), kept(TAKEN_OUT).taken_out_of_rules_file()],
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
            lessons: &[docs.lesson],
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
    assert_shown(&body["review"], docs.lesson);
    Ok(())
}

fn assert_shown(review: &Value, lesson: i64) {
    for time in ["reviewed_at", "read_through", "oldest_waiting"] {
        assert!(review[time].is_string(), "{time}");
    }
    let lengths = ["decisions", "findings", "questions", "merged"]
        .map(|list| review[list].as_array().map(Vec::len));
    assert_eq!(lengths, [Some(2), Some(3), Some(12), Some(0)]);
    for (path, value) in [
        ("/version", json!(3)),
        ("/read_through_item", json!(17)),
        ("/verdicts_waiting", json!(3)),
        ("/decisions/0/lesson_id", json!(lesson)),
        ("/decisions/0/decision", json!("keep")),
        ("/decisions/0/sessions_in_14_days/judged", json!(12)),
        ("/findings/2/detail", json!("THIRD in full")),
        ("/questions/0/last_asked_in_version", json!(2)),
        ("/questions/1/last_asked_at", Value::Null),
    ] {
        assert_eq!(review.pointer(path), Some(&value), "{path}");
    }
}

fn points(entry: &ReviewEntry) -> Vec<&str> {
    entry.findings.iter().map(|f| f.point.as_str()).collect()
}

async fn assert_each_version_is_listed_once(
    served: &Served,
    reviews: &Reviews,
) -> anyhow::Result<()> {
    let pages = every_page(&served.base).await?;
    assert!(
        pages
            .iter()
            .all(|page| page.since == reviews.noted && page.until < Utc::now())
    );
    let on_pages = |of: &str| -> Vec<(usize, ReviewEntry)> {
        let entries = pages.iter().enumerate();
        entries
            .flat_map(|(n, page)| page.entries.iter().map(move |entry| (n, entry.clone())))
            .filter(|(_, entry)| entry.project.ends_with(of))
            .collect()
    };
    let docs = on_pages("docs");
    let listed: Vec<_> = docs.iter().map(|(_, e)| (e.version, points(e))).collect();
    assert_eq!(listed, [(2, vec!["SECOND"]), (3, vec!["THIRD"])]);
    assert!(docs[0].0 < docs[1].0, "they are on different pages");
    assert_eq!(docs[1].1.findings_standing, 2);
    assert_eq!(docs[1].1.kept, [reviews.docs.lesson]);
    assert_eq!(docs[1].1.prompt_only, [TAKEN_OUT]);
    let wide = on_pages("wide");
    let versions: Vec<i32> = wide.iter().map(|(_, entry)| entry.version).collect();
    assert_eq!(versions, [1, 2, 3]);
    assert!(
        wide[0].0 < wide[1].0,
        "one created_at on either side of a cut"
    );
    for (_, entry) in wide {
        let parts = (
            entry.findings.len(),
            entry.questions.len(),
            entry.kept.len(),
        );
        assert_eq!(parts, (10, 5, MAX_NEW));
        assert!(serde_json::to_string(&entry)?.chars().count() <= 6_000);
    }
    Ok(())
}

async fn assert_a_late_review_waits_for_the_next_day(
    served: &Served,
    reviews: &Reviews,
) -> anyhow::Result<()> {
    let first: ReviewPage = reqwest::get(format!("{}{ROUTE}", served.base))
        .await?
        .json()
        .await?;
    let late = Assessment::default().next(Change {
        findings: vec![finding("LATE")],
        ..Change::default()
    });
    let meanwhile = reviewed_project(served, "/reviews/meanwhile").await?;
    let after = first.until + Duration::seconds(1);
    save(served, &meanwhile, &late, after).await?;
    let cursor = first.next.clone().unwrap_or_default();
    let rest = reqwest::get(format!("{}{ROUTE}?cursor={cursor}", served.base)).await?;
    assert_eq!(rest.status(), StatusCode::OK);
    assert!(!rest.text().await?.contains("LATE"), "the window was fixed");
    let earlier = Duration::hours(1);
    sqlx::query(
        "UPDATE state.actor_checkpoints SET created_at = created_at - interval '1 hour'
          WHERE project_work_id IS NOT NULL",
    )
    .execute(served.persist.pool())
    .await?;
    let told = json!({"project_reviews_until": first.until - earlier});
    note(served, reviews.docs.id, told).await?;
    let next_day = every_page(&served.base).await?;
    let later: Vec<_> = next_day
        .iter()
        .flat_map(|page| &page.entries)
        .map(points)
        .collect();
    assert_eq!(later, [["LATE"]]);
    Ok(())
}

#[tokio::test]
async fn project_state_shows_its_last_review() -> anyhow::Result<()> {
    let Some(served) = serve().await? else {
        return Ok(());
    };
    let reviews = seed_reviews(&served).await?;
    assert_each_version_is_listed_once(&served, &reviews).await?;
    assert_a_late_review_waits_for_the_next_day(&served, &reviews).await?;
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
