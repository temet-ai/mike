use chrono::{DateTime, Utc};

use crate::store::persistence::PersistError;

pub use crate::lesson_cache::marks::ChangeMark;

#[derive(Debug, Clone, sqlx::FromRow)]
pub struct InjectableLessonRow {
    pub id: i64,
    pub project_id: i64,
    pub kind: String,
    pub text: String,
    pub topic: Option<String>,
    pub agent_id: Option<i64>,
    pub revision: i32,
    pub route: Option<String>,
    pub source_session: Option<String>,
    pub audience: Option<String>,
    pub audience_role: Option<String>,
    pub project_path: String,
    pub only_for_prompts: bool,
}

const FINGERPRINT: &str = "SELECT g.generation,
        (SELECT count(*) FROM memory.lessons l
          WHERE l.expires_at IS NOT NULL AND l.expires_at <= NOW()),
        (SELECT min(l.expires_at) FROM memory.lessons l WHERE l.expires_at > NOW())
   FROM memory.change_generations g
  WHERE g.name = 'lessons'";

struct InjectableLessons;

#[derive(Clone)]
struct Expiring {
    mark: ChangeMark,
    next_expiry: Option<DateTime<Utc>>,
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn injectable_lessons_fingerprint(self) -> Result<ChangeMark, PersistError> {
        let kept = self
            .kept_generation_while::<InjectableLessons, _, _, _>(
                || self.read_injectable_lessons_fingerprint(),
                |kept: &Expiring| kept.next_expiry.is_none_or(|at| at > Utc::now()),
            )
            .await?;
        Ok(kept.mark)
    }

    async fn read_injectable_lessons_fingerprint(self) -> Result<Expiring, PersistError> {
        crate::metrics::time_db("injectable_lessons_fingerprint", async move {
            let row: (i64, i64, Option<DateTime<Utc>>) =
                sqlx::query_as(FINGERPRINT).fetch_one(&self.pool).await?;
            Ok(Expiring {
                mark: ChangeMark {
                    generation: row.0,
                    expired: row.1,
                },
                next_expiry: row.2,
            })
        })
        .await
    }

    pub async fn list_project_injectable_lessons(
        self,
    ) -> Result<Vec<InjectableLessonRow>, PersistError> {
        let machine = self.host_machine();
        crate::metrics::time_db("list_project_injectable_lessons", async move {
            let rows = sqlx::query_as::<_, InjectableLessonRow>(
                // grader-allow: reads memory.lessons.revision and memory.lesson_routes, added in 20261115140100, before their .sqlx entries are prepared
                include_str!("injectable.sql"),
            )
            .bind(machine)
            .fetch_all(&self.pool)
            .await?;
            Ok(rows)
        })
        .await
    }
}

#[cfg(test)]
#[path = "injectable_tests.rs"]
mod injectable_tests;
