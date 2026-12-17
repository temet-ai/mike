use std::collections::BTreeSet;

use super::world::World;
use crate::project_review::assessment::{Decision, MAX_CHARS as SAVED, MAX_LESSONS};
use crate::project_review::prompt::{FindingAnswer, MAX_CHARS, SYSTEM};
use crate::project_review::questions::MAX_SHOWN;
use crate::project_review::test_support::{decide_all, lessons, to_decide, verdicts_in};
use crate::project_review::text::chars;

async fn assert_within_limits(w: &World, project: i64) -> anyhow::Result<()> {
    let request = chars(SYSTEM) + chars(&w.local.last());
    assert!(request <= MAX_CHARS, "{request}");
    let saved = w.saved(project).await?;
    assert!(saved.chars() <= SAVED, "{}", saved.chars());
    assert!(saved.lessons.len() <= MAX_LESSONS);
    Ok(())
}

#[tokio::test]
async fn forty_reviews_stay_within_the_budget() -> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("/review/forty").await?;
    let settled = w.lesson(project, "Settled in the first review.").await?;
    w.judged((project, settled), "not_applicable", 50, 1_400)
        .await?;
    w.accepted(project).await?;
    for review in 2..=40 {
        let texts: Vec<String> = (0..3)
            .map(|n| format!("Lesson {review}.{n} \"quoted\": {}", "words ".repeat(60)))
            .collect();
        let at = 1_400 - review * 20;
        for lesson in lessons(&w.persist, project, &texts).await? {
            w.judged((project, lesson), "ignored", 7, at).await?;
        }
        w.judged((project, settled), "not_applicable", 1, at)
            .await?;
        w.local.next(move |user| {
            let mut answer = decide_all(user, Decision::Watch);
            answer.standing = (1..200).map(|id| format!("F{id}")).collect();
            answer.findings = vec![
                FindingAnswer {
                    point: format!("{review} \"{}", "point ".repeat(40)),
                    detail: "\"detail\" ".repeat(40),
                };
                2
            ];
            answer.lessons[0].question = "What \"settles\" it? ".repeat(20);
            answer.lessons[0].waits_for = "verdicts ".repeat(20);
            Ok(answer)
        });
        w.accepted(project).await?;
        let request = w.local.last();
        assert!(!to_decide(&request).contains(&settled), "review {review}");
        assert!(request.contains(&format!("L{settled} kept: ")));
        assert_eq!(verdicts_in(&request).len(), 22);
        assert_within_limits(&w, project).await?;
    }
    let saved = w.saved(project).await?;
    assert_eq!((saved.version, saved.findings.len()), (40, 10));
    assert!(saved.lessons.iter().all(|entry| entry.id != settled));
    w.finish().await
}

#[tokio::test]
async fn open_questions_beyond_the_limit_are_asked_in_turn() -> anyhow::Result<()> {
    let w = World::new().await?;
    let project = w.project("/review/questions").await?;
    let busy = w.lesson(project, "Judged in every review.").await?;
    w.judged((project, busy), "ignored", 20, 1_400).await?;
    w.local.next(|user| Ok(decide_all(user, Decision::Watch)));
    w.accepted(project).await?;
    let texts: Vec<String> = (0..35).map(|n| format!("Lesson {n}")).collect();
    let others = lessons(&w.persist, project, &texts).await?;
    let questions: Vec<i64> = sqlx::query_scalar(
        "INSERT INTO state.project_review_questions
             (project_work_id, lesson_id, lesson_revision, question, waits_for, evidence)
         SELECT w.id, l.id, 1, rpad('Open on ' || l.id || ' ', 220, 'q'), repeat('w', 100),
                array_fill(10000000::bigint, ARRAY[10])
           FROM state.project_work w, unnest($1::bigint[]) AS l(id) RETURNING id",
    )
    .bind(&others)
    .fetch_all(w.persist.pool())
    .await?;

    let mut asked = BTreeSet::new();
    for review in 1..=9 {
        w.judged((project, busy), "ignored", 14, 1_400 - review * 20)
            .await?;
        for lesson in &others[..6] {
            w.judged((project, *lesson), "ignored", 1, 1_400 - review * 20)
                .await?;
        }
        w.local.next(|user| Ok(decide_all(user, Decision::Watch)));
        w.accepted(project).await?;
        let request = w.local.last();
        let shown: Vec<i64> = questions
            .iter()
            .copied()
            .filter(|id| request.contains(&format!("Q{id} on ")))
            .collect();
        assert!((4..=MAX_SHOWN).contains(&shown.len()), "{shown:?}");
        assert_eq!(w.saved(project).await?.open_questions, 35);
        asked.extend(shown);
        assert_within_limits(&w, project).await?;
    }
    assert_eq!(asked.len(), 35);
    let open = "SELECT count(*) FROM state.project_review_questions WHERE closed_reason IS NULL";
    assert_eq!(w.count(open).await?, 35);
    w.finish().await
}
