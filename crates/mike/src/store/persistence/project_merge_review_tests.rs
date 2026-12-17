use uuid::Uuid;

use crate::project_review::accept::Accepted;
use crate::project_review::assessment::Decision;
use crate::project_review::prompt::{Answer, FindingAnswer, MAX_CHARS, QuestionAnswer, SYSTEM};
use crate::project_review::review::{Outcome, Reviewer, Unanswered};
use crate::project_review::test_support::{
    Judged, Local, boot, claim, decide_all, judge, lessons, make_due, no_embedder, review_once,
    verdicts_in,
};
use crate::project_review::text::chars;
use crate::scoped_work::Executor;
use crate::store::persistence::PersistHandle;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};
use crate::store::persistence::web_repo::WebPersist as _;

#[derive(Debug, Clone)]
struct Project {
    id: i64,
    uuid: Uuid,
    name: &'static str,
    lessons: Vec<i64>,
}

struct World {
    db: TestDbHandle,
    persist: PersistHandle,
    executor: Executor,
    a: Project,
    b: Project,
    c: Project,
}

struct MergesMeanwhile<'a> {
    persist: &'a PersistHandle,
    source: &'a Project,
    target: &'a Project,
}

async fn merge(persist: &PersistHandle, source: &Project, target: &Project) -> anyhow::Result<()> {
    persist
        .web()
        .merge_project_into(&source.id.to_string(), target.uuid)
        .await
        .map_err(|error| anyhow::anyhow!("{error:?}"))?;
    Ok(())
}

impl Reviewer for MergesMeanwhile<'_> {
    fn model(&self) -> &str {
        "slow"
    }

    async fn ask(&self, user: &str) -> Result<Answer, Unanswered> {
        merge(self.persist, self.source, self.target)
            .await
            .map_err(|error| Unanswered::Failed(error.to_string()))?;
        Ok(decide_all(user, Decision::Keep))
    }
}

impl World {
    async fn new() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        let persist = db.persist().await?;
        let executor = boot(&persist).await?;
        let a = project(&persist, "/merge/a").await?;
        let b = project(&persist, "/merge/b").await?;
        let c = project(&persist, "/merge/c").await?;
        Ok(Self {
            db,
            persist,
            executor,
            a,
            b,
            c,
        })
    }

    async fn judged(&self, project: &Project, sessions: i32, at: i32) -> anyhow::Result<Vec<i64>> {
        let mut items = Vec::new();
        for lesson in &project.lessons {
            let judged = Judged {
                project: project.id,
                lesson: *lesson,
                label: "ignored",
                sessions,
                minutes_ago: at,
            };
            items.extend(judge(&self.persist, judged).await?);
        }
        Ok(items)
    }

    async fn review(&self, project: &Project, by: &impl Reviewer) -> anyhow::Result<Outcome> {
        make_due(&self.persist, project.id).await?;
        let (reviewed, outcome) =
            review_once(&self.persist, self.executor, &no_embedder(), by).await?;
        assert_eq!(reviewed, project.id);
        Ok(outcome)
    }

    async fn accepted(&self, project: &Project, by: &impl Reviewer) -> anyhow::Result<Accepted> {
        match self.review(project, by).await? {
            Outcome::Accepted(accepted) => Ok(accepted),
            other => anyhow::bail!("not accepted: {other:?}"),
        }
    }

    async fn carried(&self) -> anyhow::Result<Vec<Option<i64>>> {
        Ok(sqlx::query_scalar(
            "SELECT accepted_by FROM state.project_review_carries ORDER BY checkpoint_id",
        )
        .fetch_all(self.persist.pool())
        .await?)
    }
}

async fn project(persist: &PersistHandle, name: &'static str) -> anyhow::Result<Project> {
    let id = seed_project(persist.pool(), name).await?;
    let uuid = sqlx::query_scalar("SELECT project_uuid FROM projects.projects WHERE id = $1")
        .bind(id)
        .fetch_one(persist.pool())
        .await?;
    let texts: Vec<String> = (0..3).map(|n| format!("{name} lesson {n}")).collect();
    Ok(Project {
        id,
        uuid,
        name,
        lessons: lessons(persist, id, &texts).await?,
    })
}

fn points(project: &Project, from: usize, to: usize) -> Vec<FindingAnswer> {
    (from..to)
        .map(|n| {
            let point = format!("{} point {n} ", project.name);
            FindingAnswer {
                detail: "d".repeat(130),
                point: format!("{point}{}", "p".repeat(120 - point.len())),
            }
        })
        .collect()
}

async fn review_twice(w: &World, project: &Project, at: [i32; 2]) -> anyhow::Result<Vec<i64>> {
    let mut read = w.judged(project, 7, at[0]).await?;
    let local = Local::default();
    let (first, name) = (points(project, 0, 5), project.name);
    local.next(move |user| {
        let mut answer = decide_all(user, Decision::Watch);
        for lesson in &mut answer.lessons {
            lesson.question = format!("{name} asks about {}?", lesson.lesson);
            lesson.waits_for = "more sessions".to_owned();
        }
        answer.findings = first.clone();
        Ok(answer)
    });
    w.accepted(project, &local).await?;
    read.extend(w.judged(project, 7, at[1]).await?);
    let second = points(project, 5, 8);
    local.next(move |user| {
        let mut answer = decide_all(user, Decision::Watch);
        answer.standing = (1..=5).map(|id| format!("F{id}")).collect();
        answer.findings = second.clone();
        Ok(answer)
    });
    w.accepted(project, &local).await?;
    Ok(read)
}

fn section<'a>(request: &'a str, from: &str, to: &str) -> &'a str {
    let rest = request.split(from).nth(1).unwrap_or_default();
    rest.split(to).next().unwrap_or_default()
}

fn assert_both_are_given(w: &World, request: &str) {
    assert!(chars(SYSTEM) + chars(request) <= MAX_CHARS);
    let findings = section(
        request,
        "## Findings of merged projects\n",
        "\n## Open questions",
    );
    assert!(chars(findings) <= 3_000, "{}", chars(findings));
    let questions = section(request, "## Open questions\n", "\n## Instruction files");
    for project in [&w.b, &w.c] {
        let own = section(findings, &format!("From {} v2", project.name), "From ");
        for finding in points(project, 0, 8) {
            assert!(
                own.contains(&finding.point),
                "{} misses {}",
                project.name,
                finding.point
            );
        }
        for lesson in &project.lessons {
            let asked = format!("{} asks about {lesson}?", project.name);
            assert_eq!(request.matches(&asked).count(), 1);
            let line = questions.lines().find(|line| line.contains(&asked));
            assert!(line.is_some_and(|l| l.contains(&format!("(from {})", project.name))));
        }
    }
}

fn settle_every_question(user: &str) -> Answer {
    let evidence: Vec<i64> = verdicts_in(user).into_keys().take(2).collect();
    let mut answer = decide_all(user, Decision::Watch);
    answer.answered = section(user, "## Open questions\n", "\n## Instruction files")
        .lines()
        .filter_map(|line| line.strip_prefix("- Q")?.split(' ').next()?.parse().ok())
        .map(|question| QuestionAnswer {
            question,
            answer: "it does".to_owned(),
            evidence: evidence.clone(),
        })
        .collect();
    answer
}

struct Verdicts {
    read: Vec<i64>,
    unread: Vec<i64>,
}

async fn review_each_alone(w: &World, local: &Local) -> anyhow::Result<Verdicts> {
    let mut read = review_twice(w, &w.b, [600, 400]).await?;
    read.extend(review_twice(w, &w.c, [900, 800]).await?);
    w.judged(&w.a, 7, 500).await?;
    w.accepted(&w.a, local).await?;
    let mut unread = w.judged(&w.b, 2, 250).await?;
    unread.extend(w.judged(&w.c, 2, 700).await?);
    unread.extend(w.judged(&w.c, 2, 200).await?);
    unread.extend(w.judged(&w.a, 7, 240).await?);
    Ok(Verdicts { read, unread })
}

async fn merge_while_a_call_is_out(
    w: &World,
    local: &Local,
    (source, target): (&Project, &Project),
) -> anyhow::Result<()> {
    let slow = MergesMeanwhile {
        persist: &w.persist,
        source,
        target,
    };
    assert_eq!(w.review(&w.a, &slow).await?, Outcome::Dropped);
    assert_eq!(w.carried().await?, [None, None]);
    local.refuses();
    let refused = w.review(&w.a, local).await?;
    anyhow::ensure!(matches!(refused, Outcome::Refused(_)), "{refused:?}");
    assert_eq!(w.carried().await?, [None, None]);
    Ok(())
}

fn assert_read_once(request: &str, verdicts: &Verdicts) {
    let given = verdicts_in(request);
    let expected = verdicts.unread.iter().map(|id| (*id, 1)).collect();
    assert_eq!(given, expected);
    assert!(verdicts.read.iter().all(|id| !given.contains_key(id)));
}

async fn assert_nothing_is_given_again(w: &World, local: &Local) -> anyhow::Result<()> {
    w.judged(&w.a, 7, 100).await?;
    w.accepted(&w.a, local).await?;
    let following = local.last();
    for gone in ["/merge/b", "/merge/c", "- M1 ", "- Q"] {
        assert!(!following.contains(gone), "{gone}");
    }
    Ok(())
}

async fn assert_settled_by(w: &World, checkpoint: i64) -> anyhow::Result<()> {
    let counts: (i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM state.project_review_questions q
                  JOIN state.project_work w ON w.id = q.project_work_id
                 WHERE w.project_id = $1 AND q.closed_by = $2),
                (SELECT count(*) FROM state.project_review_questions),
                (SELECT count(*) FROM state.project_work
                  WHERE purpose = 'memory_review' AND closed_reason = 'merged'),
                (SELECT count(*) FROM state.project_review_exceptions)",
    )
    .bind(w.a.id)
    .bind(checkpoint)
    .fetch_one(w.persist.pool())
    .await?;
    assert_eq!(counts, (6, 6, 2, 0));
    assert!(claim(&w.persist, w.executor).await?.is_none());
    Ok(())
}

async fn merged_reviews_are_read_once(chained: bool) -> anyhow::Result<()> {
    let w = World::new().await?;
    let local = Local::default();
    let verdicts = review_each_alone(&w, &local).await?;
    let (first, last) = if chained {
        ((&w.c, &w.b), (&w.b, &w.a))
    } else {
        ((&w.b, &w.a), (&w.c, &w.a))
    };
    merge(&w.persist, first.0, first.1).await?;
    merge_while_a_call_is_out(&w, &local, last).await?;
    local.next(|user| Ok(settle_every_question(user)));
    let accepted = w.accepted(&w.a, &local).await?;
    let request = local.last();
    assert_both_are_given(&w, &request);
    assert_read_once(&request, &verdicts);
    assert_eq!(w.carried().await?, [Some(accepted.checkpoint); 2]);
    assert_settled_by(&w, accepted.checkpoint).await?;
    assert_nothing_is_given_again(&w, &local).await?;
    w.persist.pool().close().await;
    w.db.cleanup().await
}

#[tokio::test]
async fn a_merge_carries_open_questions() -> anyhow::Result<()> {
    merged_reviews_are_read_once(false).await?;
    merged_reviews_are_read_once(true).await
}
