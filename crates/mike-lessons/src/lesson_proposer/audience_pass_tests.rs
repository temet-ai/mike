use std::collections::BTreeMap;
use std::sync::Mutex;

use super::*;
use crate::llm::decisions::Answer;
use crate::store::persistence::lessons::NewLessonWrite;
use crate::store::persistence::test_support;

struct Stub {
    asked: Mutex<Vec<i64>>,
    answer: fn(i64) -> Option<&'static str>,
    refused_a_call: bool,
}

impl Stub {
    fn new(answer: fn(i64) -> Option<&'static str>) -> Self {
        Self {
            asked: Mutex::new(Vec::new()),
            answer,
            refused_a_call: false,
        }
    }

    fn asked(&self) -> Vec<i64> {
        let mut asked = self
            .asked
            .lock()
            .map(|asked| asked.clone())
            .unwrap_or_default();
        asked.sort_unstable();
        asked
    }
}

#[async_trait::async_trait]
impl Asker for Stub {
    async fn reserve(&self) -> Reservation {
        if self.refused_a_call {
            Reservation::Refused
        } else {
            Reservation::Reserved
        }
    }

    async fn ask(&self, lessons: &[LessonForAudience]) -> Asked {
        if let Ok(mut asked) = self.asked.lock() {
            asked.extend(lessons.iter().map(|lesson| lesson.id));
        }
        let answers: BTreeMap<String, Answer> = lessons
            .iter()
            .filter_map(|lesson| {
                let code = (self.answer)(lesson.id)?;
                Some((
                    key(lesson.id),
                    Answer::Choice {
                        choice: code.to_owned(),
                        probabilities: BTreeMap::new(),
                        confidence: Some(0.9),
                    },
                ))
            })
            .collect();
        Asked {
            answers,
            expected: lessons.len(),
            ..Asked::default()
        }
    }
}

struct AnswersOneTopic;

#[async_trait::async_trait]
impl Asker for AnswersOneTopic {
    async fn ask(&self, lessons: &[LessonForAudience]) -> Asked {
        let answers = lessons
            .iter()
            .filter(|lesson| lesson.topic.as_deref() == Some("answered"))
            .map(|lesson| {
                let answer = Answer::Choice {
                    choice: "any".to_owned(),
                    probabilities: BTreeMap::new(),
                    confidence: Some(0.9),
                };
                (key(lesson.id), answer)
            })
            .collect();
        Asked {
            answers,
            expected: lessons.len(),
            ..Asked::default()
        }
    }
}

struct Fixture {
    db: test_support::TestDbHandle,
    handle: PersistHandle,
    project_id: i64,
}

impl Fixture {
    async fn new() -> anyhow::Result<Option<Self>> {
        let Some(db) = test_support::acquire_ephemeral_db().await? else {
            return Ok(None);
        };
        let handle = db.persist().await?;
        let project_id = test_support::seed_project(handle.pool(), "/tmp/lesson-audience").await?;
        Ok(Some(Self {
            db,
            handle,
            project_id,
        }))
    }

    async fn lesson(&self, text: &str) -> anyhow::Result<i64> {
        let row = self
            .handle
            .lessons()
            .create_lesson_with_topic(NewLessonWrite {
                project_id: self.project_id,
                kind: "correction",
                text,
                topic: None,
                source_turn_id: None,
                agent_id: None,
                session_db_id: None,
                request_id: None,
            })
            .await?;
        Ok(row.id)
    }

    async fn audience(&self, id: i64) -> anyhow::Result<Option<String>> {
        Ok(
            sqlx::query_scalar("SELECT audience FROM memory.lessons WHERE id = $1")
                .bind(id)
                .fetch_one(self.handle.pool())
                .await?,
        )
    }

    async fn generation(&self) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "SELECT generation FROM memory.change_generations WHERE name = 'lessons'",
        )
        .fetch_one(self.handle.pool())
        .await?)
    }
}

fn operator_when_odd(id: i64) -> Option<&'static str> {
    Some(if id % 2 == 1 { "operator" } else { "any" })
}

#[tokio::test]
async fn audience_pass_stub_decider_fills_only_null_rows_and_bumps_generation() -> anyhow::Result<()>
{
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let decided = fx.lesson("Ask Dawid before closing his sessions.").await?;
    sqlx::query("UPDATE memory.lessons SET audience = 'any' WHERE id = $1")
        .bind(decided)
        .execute(fx.handle.pool())
        .await?;
    let first = fx.lesson("Run cargo fmt before pushing.").await?;
    let second = fx.lesson("Tell the operator when a deploy lands.").await?;
    let before = fx.generation().await?;

    let stub = Stub::new(operator_when_odd);
    let report = decide_batch(&fx.handle, &stub).await;

    assert_eq!(stub.asked(), vec![first, second]);
    assert_eq!(report.decided, 2);
    assert_eq!(fx.audience(decided).await?.as_deref(), Some("any"));
    for id in [first, second] {
        let expected = operator_when_odd(id);
        assert_eq!(fx.audience(id).await?.as_deref(), expected, "{id}");
    }
    assert!(fx.generation().await? > before);
    let again = decide_batch(&fx.handle, &stub).await;
    assert_eq!(again, AudienceReport::default());
    fx.db.cleanup().await
}

#[tokio::test]
async fn audience_pass_budget_refusal_stops_before_asking() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let lesson = fx.lesson("Run the tests once.").await?;
    let stub = Stub {
        refused_a_call: true,
        ..Stub::new(operator_when_odd)
    };
    let report = decide_batch(&fx.handle, &stub).await;
    assert!(report.budget_exhausted);
    assert!(stub.asked().is_empty());
    assert_eq!(fx.audience(lesson).await?, None);
    fx.db.cleanup().await
}

#[tokio::test]
async fn audience_pass_lesson_the_answer_leaves_out_stays_open() -> anyhow::Result<()> {
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let lesson = fx.lesson("Keep the brief short.").await?;
    let stub = Stub::new(|_| None);
    let report = decide_batch(&fx.handle, &stub).await;
    assert_eq!((report.decided, report.unanswered), (0, 1));
    assert_eq!(fx.audience(lesson).await?, None);
    fx.db.cleanup().await
}

#[tokio::test]
async fn audience_pass_lessons_never_answered_do_not_keep_the_others_waiting() -> anyhow::Result<()>
{
    let Some(fx) = Fixture::new().await? else {
        return Ok(());
    };
    let batch = usize::try_from(AUDIENCES_PER_TICK)?;
    for n in 0..batch {
        fx.lesson(&format!("Never answered {n}.")).await?;
    }
    let behind = fx.lesson("Run the tests once.").await?;
    sqlx::query("UPDATE memory.lessons SET topic = 'answered' WHERE id = $1")
        .bind(behind)
        .execute(fx.handle.pool())
        .await?;
    let stub = AnswersOneTopic;
    let mut passes = 0;
    while fx.audience(behind).await?.is_none() {
        assert!(passes < 100, "the lesson behind a full batch had no turn");
        decide_batch(&fx.handle, &stub).await;
        passes += 1;
    }
    let open = fx
        .handle
        .lessons()
        .lessons_without_audience(100, &[])
        .await?;
    assert_eq!(open.len(), batch);
    fx.db.cleanup().await
}

#[test]
fn audience_questions_ask_one_choice_per_lesson() {
    let lessons = [LessonForAudience {
        id: 7,
        revision: 1,
        project_id: Some(1),
        kind: "correction".to_owned(),
        text: "Quote Dawid's words.".to_owned(),
        topic: None,
    }];
    let questions = questions(&lessons);
    assert_eq!(questions.keys().collect::<Vec<_>>(), vec!["audience_7"]);
    assert!(state(&lessons)["lessons"]["7"]["text"].is_string());
}

fn picked(code: &str, p: f64) -> Asked {
    Asked::answered(BTreeMap::from([(
        key(7),
        Answer::Choice {
            choice: code.to_owned(),
            probabilities: BTreeMap::from([(code.to_owned(), p)]),
            confidence: None,
        },
    )]))
}

#[test]
fn an_unsure_any_does_not_reach_sessions_nobody_attends() {
    assert_eq!(
        audience_of(&picked("any", 0.55), 7),
        Some(Decided {
            audience: LessonAudience::Operator,
            narrowed: true,
        })
    );
    assert_eq!(
        audience_of(&picked("any", 0.6), 7).map(|d| d.audience),
        Some(LessonAudience::Any)
    );
    assert_eq!(
        audience_of(&picked("operator", 0.51), 7).map(|d| d.narrowed),
        Some(false)
    );
}
