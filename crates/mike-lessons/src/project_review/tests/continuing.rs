use std::collections::BTreeMap;

use super::world::World;
use crate::project_review::assessment::Decision;
use crate::project_review::prompt::FindingAnswer;
use crate::project_review::review::Outcome;
use crate::project_review::test_support::{decide_all, lessons, to_decide, verdicts_in};

fn assert_each_once(requests: &[String], verdicts: &[i64]) {
    let mut seen: BTreeMap<i64, usize> = BTreeMap::new();
    for request in requests {
        for (id, times) in verdicts_in(request) {
            *seen.entry(id).or_default() += times;
        }
    }
    let expected: BTreeMap<i64, usize> = verdicts.iter().map(|id| (*id, 1)).collect();
    assert_eq!(seen, expected);
}

async fn long_lessons(w: &World, project: i64) -> anyhow::Result<Vec<i64>> {
    let texts: Vec<String> = (0..30)
        .map(|n| format!("Open lesson {n}: {}", "says what to do here ".repeat(60)))
        .collect();
    let mut verdicts = Vec::new();
    for lesson in lessons(&w.persist, project, &texts).await? {
        verdicts.extend(w.judged((project, lesson), "ignored", 2, 700).await?);
    }
    Ok(verdicts)
}

async fn review_a_with_a_finding(w: &World, a: i64) -> anyhow::Result<()> {
    w.local.next(|user| {
        let mut answer = decide_all(user, Decision::Keep);
        answer.findings.push(FindingAnswer {
            point: "A repeats its README".to_owned(),
            detail: "Lesson and README say the same.".to_owned(),
        });
        Ok(answer)
    });
    w.accepted(a).await?;
    Ok(())
}

async fn review_b_with_a_question(w: &World, b: i64) -> anyhow::Result<()> {
    w.local.next(|user| {
        let mut answer = decide_all(user, Decision::Watch);
        answer.lessons[0].question = "Does B need it?".to_owned();
        Ok(answer)
    });
    w.accepted(b).await?;
    Ok(())
}

#[tokio::test]
async fn a_second_review_continues_only_its_own_project() -> anyhow::Result<()> {
    let w = World::new().await?;
    let (a, b) = (w.project("/review/a").await?, w.project("/review/b").await?);
    let settled = w.lesson(a, "Settled text of project A.").await?;
    let other = w.lesson(b, "Text of project B.").await?;
    let mut verdicts = w.judged((a, settled), "not_applicable", 320, 900).await?;
    let mut accepted = Vec::new();

    review_a_with_a_finding(&w, a).await?;
    accepted.push(w.local.last());
    assert_eq!(verdicts_in(&accepted[0]).len(), 300, "the number cut it");
    assert_eq!(w.due_in_hours(a).await?, 1);
    let first = w.saved(a).await?;
    w.judged((b, other), "used", 25, 800).await?;
    review_b_with_a_question(&w, b).await?;
    assert_eq!(w.due_in_hours(b).await?, 20);

    verdicts.extend(long_lessons(&w, a).await?);
    w.local.refuses();
    assert!(matches!(w.review(a).await?, Outcome::Refused(_)));
    assert_eq!(w.saved(a).await?, first);
    let refused = w.local.last();
    w.accepted(a).await?;
    let second = w.local.last();
    assert_eq!(second, refused, "the same verdicts are read again");
    assert_eq!(w.due_in_hours(a).await?, 1, "the size cut it");

    assert!(second.contains(&first.render()) && first.render().contains("A repeats its README"));
    for foreign in [
        "Text of project B",
        "Does B need it?",
        &format!("L{other} "),
    ] {
        assert!(!second.contains(foreign), "{foreign}");
    }
    assert!(!second.contains("Settled text of project A"));
    assert!(second.contains(&format!("L{settled} kept: ")));
    assert!(!to_decide(&second).contains(&settled));

    accepted.push(second);
    verdicts.extend(w.judged((a, settled), "ignored", 20, 600).await?);
    while w.waiting(a).await? >= 20 {
        w.accepted(a).await?;
        accepted.push(w.local.last());
    }
    assert_eq!(w.waiting(a).await?, 0);
    assert_each_once(&accepted, &verdicts);
    w.finish().await
}
