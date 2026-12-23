use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde::Serialize;
use uuid::Uuid;

use crate::finish_checks::asks;
use crate::store::persistence::PersistError;

pub const MAX_CASES: i64 = 50;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum CaseKind {
    Find,
    Correction,
    Turn,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LessonCase {
    pub kind: CaseKind,
    pub turn_id: i64,
    pub session_id: Uuid,
    pub session_title: Option<String>,
    pub project_path: Option<String>,
    pub at: DateTime<Utc>,
    pub asks: Option<String>,
    pub answer: Option<String>,
    pub said: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct LessonCases {
    pub cases: Vec<LessonCase>,
    pub cases_left_out: i64,
    pub finds_behind: i64,
    pub corrections_behind: i64,
}

struct CaseRow {
    operator_turn_id: i64,
    check_turn_id: Option<i64>,
    is_correction: bool,
    stored_cases: i64,
    stored_finds: i64,
    stored_corrections: i64,
    session_id: Uuid,
    session_title: Option<String>,
    project_path: Option<String>,
    at: DateTime<Utc>,
    user_prompt: Option<String>,
    opening: Option<String>,
    correction: Option<String>,
    answer_as_read: Option<String>,
    said_as_read: Option<String>,
}

impl CaseRow {
    fn kind(&self) -> CaseKind {
        match (self.check_turn_id, self.is_correction) {
            (Some(_), _) => CaseKind::Find,
            (None, true) => CaseKind::Correction,
            (None, false) => CaseKind::Turn,
        }
    }

    fn into_case(self, answers: &HashMap<i64, String>) -> LessonCase {
        let kind = self.kind();
        let found = self.check_turn_id.and_then(|turn| answers.get(&turn));
        let asked_at_the_check = self.opening.as_deref().and_then(asks).map(str::to_owned);
        LessonCase {
            kind,
            turn_id: self.check_turn_id.unwrap_or(self.operator_turn_id),
            session_id: self.session_id,
            session_title: self.session_title,
            project_path: self.project_path,
            at: self.at,
            asks: asked_at_the_check.or(self.user_prompt),
            answer: answers
                .get(&self.operator_turn_id)
                .cloned()
                .or(self.answer_as_read),
            said: found.cloned().or(self.correction).or(self.said_as_read),
        }
    }
}

fn length(case: &LessonCase) -> usize {
    case.said
        .as_deref()
        .map_or(0, |said| said.trim().chars().count())
}

fn fullest_then_newest(mut cases: Vec<LessonCase>) -> Vec<LessonCase> {
    cases.sort_by(|a, b| b.at.cmp(&a.at).then(b.turn_id.cmp(&a.turn_id)));
    let fullest = cases
        .iter()
        .enumerate()
        .rev()
        .max_by_key(|(_, case)| length(case))
        .map_or(0, |(at, _)| at);
    if let Some(older) = cases.get_mut(..=fullest) {
        older.rotate_right(1);
    }
    cases
}

impl crate::store::persistence::lessons_repo::LessonsDb<'_> {
    pub async fn lesson_cases(
        self,
        lesson_id: i64,
        limit: i64,
    ) -> Result<LessonCases, PersistError> {
        crate::metrics::time_db("lesson_cases", async move {
            let rows = sqlx::query_file_as!(
                CaseRow,
                "src/store/persistence/lessons/cases.sql",
                lesson_id,
                limit,
            )
            .fetch_all(&self.pool)
            .await?;
            let (stored, finds_behind, corrections_behind) =
                rows.first().map_or((0, 0, 0), |row| {
                    (row.stored_cases, row.stored_finds, row.stored_corrections)
                });
            let turn_ids: Vec<i64> = rows
                .iter()
                .flat_map(|row| [Some(row.operator_turn_id), row.check_turn_id])
                .flatten()
                .collect();
            let answers = self.turn_answers(&turn_ids).await?;
            let cases: Vec<LessonCase> = rows
                .into_iter()
                .map(|row| row.into_case(&answers))
                .collect();
            Ok(LessonCases {
                cases_left_out: stored - cases.len() as i64,
                finds_behind,
                corrections_behind,
                cases: fullest_then_newest(cases),
            })
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn case(turn_id: i64, minute: i64, said: Option<&str>) -> LessonCase {
        LessonCase {
            kind: CaseKind::Find,
            turn_id,
            session_id: Uuid::nil(),
            session_title: None,
            project_path: None,
            at: DateTime::UNIX_EPOCH + chrono::Duration::minutes(minute),
            asks: None,
            answer: None,
            said: said.map(str::to_owned),
        }
    }

    fn order(cases: Vec<LessonCase>) -> Vec<i64> {
        fullest_then_newest(cases)
            .iter()
            .map(|case| case.turn_id)
            .collect()
    }

    #[test]
    fn fullest_then_newest_opens_with_the_longest_and_follows_with_the_newest() {
        let cases = vec![
            case(1, 1, Some("The map was old.")),
            case(
                2,
                2,
                Some("The map was old, and so was the list beside it."),
            ),
            case(3, 3, None),
            case(4, 4, Some("Let me look.")),
        ];
        assert_eq!(order(cases), [2, 4, 3, 1]);
    }

    #[test]
    fn fullest_then_newest_of_equal_answers_is_newest_first() {
        let cases = vec![case(1, 1, Some("same")), case(2, 2, Some("same"))];
        assert_eq!(order(cases), [2, 1]);
        assert_eq!(order(Vec::new()), Vec::<i64>::new());
    }
}
