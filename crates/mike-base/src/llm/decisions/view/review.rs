use std::fmt;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::llm::decisions::{DecisionStore, Question};
use crate::store::persistence::PersistError;

pub const SOURCE: &str = "decision_page_review";
const SOURCE_VERSION: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Cause {
    WrongSubject,
    MissingCandidate,
    MissingEvidence,
    StaleState,
    Truncation,
    Wording,
    InvalidOptions,
    ModelError,
    Threshold,
    Composition,
    LateDelivery,
    ConsumerIgnoredResult,
    IncorrectLabel,
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Verdict {
    Corrected(String),
    Excluded(String),
}

impl Verdict {
    fn parts(&self) -> (&'static str, &str) {
        match self {
            Self::Corrected(value) => ("settled", value),
            Self::Excluded(value) => ("excluded", value),
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct Given {
    question_key: String,
    corrected: Option<String>,
    excluded: Option<String>,
    cause: Cause,
    remedy: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(try_from = "Given")]
pub struct Review {
    pub question_key: String,
    pub verdict: Verdict,
    pub cause: Cause,
    pub remedy: Option<String>,
}

impl TryFrom<Given> for Review {
    type Error = &'static str;

    fn try_from(given: Given) -> Result<Self, Self::Error> {
        let verdict = match (given.corrected, given.excluded) {
            (Some(value), None) => Verdict::Corrected(value),
            (None, Some(value)) => Verdict::Excluded(value),
            _ => return Err("give either corrected or excluded, and only one of them"),
        };
        Ok(Self {
            question_key: given.question_key,
            verdict,
            cause: given.cause,
            remedy: given.remedy,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refused {
    NoRecord(i64),
    NoQuestion(String),
    NotAnAnswer { value: String, answers: Vec<String> },
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoRecord(id) => write!(f, "no decision {id}"),
            Self::NoQuestion(key) => write!(f, "the decision has no question {key}"),
            Self::NotAnAnswer { value, answers } => write!(
                f,
                "{value} is not an answer to this question; use one of {}",
                answers.join(", ")
            ),
        }
    }
}

pub fn answers_to(question: &Question) -> Vec<String> {
    match question {
        Question::Noul { .. } => vec!["true".to_owned(), "false".to_owned()],
        Question::Choice { criteria, .. } => criteria.keys().cloned().collect(),
        Question::Score { criteria, .. } => (0..criteria.len()).map(|i| i.to_string()).collect(),
    }
}

pub fn check(question: &Question, verdict: &Verdict) -> Result<(), Refused> {
    let (_, value) = verdict.parts();
    let answers = answers_to(question);
    if answers.iter().any(|a| a == value) {
        return Ok(());
    }
    Err(Refused::NotAnAnswer {
        value: value.to_owned(),
        answers,
    })
}

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct Reviewed {
    point: String,
    axis: String,
    item_key: String,
    question: Option<Value>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, sqlx::FromRow)]
pub struct ReviewLine {
    pub axis: String,
    pub state: String,
    pub value: String,
    pub record_id: i64,
    pub question_key: String,
    pub answered: Option<String>,
    pub cause: String,
    pub remedy: Option<String>,
    pub at: DateTime<Utc>,
    pub assisted: bool,
    pub reviewer: Option<String>,
    pub checked_after: i64,
    pub right_after: i64,
}

fn source_key(record: i64, question_key: &str) -> String {
    format!("record:{record}/{question_key}")
}

fn observation(record: i64, about: &Reviewed, review: &Review, seen: &Value, via: &Value) -> Value {
    let (state, value) = review.verdict.parts();
    let now = Utc::now();
    json!([{
        "point": about.point,
        "axis": about.axis,
        "item_key": about.item_key,
        "state": state,
        "value": value,
        "writer": "unknown",
        "source": SOURCE,
        "source_version": SOURCE_VERSION,
        "source_key": source_key(record, &review.question_key),
        "assisted": true,
        "partial": false,
        "observed_at": now,
        "available_at": now,
        "detail": {
            "record_id": record,
            "question_key": review.question_key,
            "answered": seen,
            "cause": review.cause,
            "remedy": review.remedy.as_deref().map(str::trim).filter(|r| !r.is_empty()),
            "reviewer": null,
            "via": via,
        },
    }])
}

impl DecisionStore<'_> {
    pub async fn review_decision(
        &self,
        record: i64,
        review: &Review,
        answered: &Value,
        via: &Value,
    ) -> Result<Result<bool, Refused>, PersistError> {
        crate::metrics::time_db("decision_view_review", async move {
            let about: Option<Reviewed> = sqlx::query_as(include_str!("sql/review.sql"))
                .bind(record)
                .bind(&review.question_key)
                .fetch_optional(self.0.pool())
                .await?;
            let Some(about) = about else {
                return Ok(Err(Refused::NoRecord(record)));
            };
            let question = about
                .question
                .as_ref()
                .and_then(|q| Question::deserialize(q).ok());
            let Some(question) = question else {
                return Ok(Err(Refused::NoQuestion(review.question_key.clone())));
            };
            if let Err(refused) = check(&question, &review.verdict) {
                return Ok(Err(refused));
            }
            let added: i64 = sqlx::query_scalar("SELECT decisions.observe($1)")
                .bind(observation(record, &about, review, answered, via))
                .fetch_one(self.0.pool())
                .await?;
            Ok(Ok(added > 0))
        })
        .await
    }

    pub async fn withdraw_review(
        &self,
        point: &str,
        record: i64,
        question_key: &str,
    ) -> Result<bool, PersistError> {
        crate::metrics::time_db("decision_view_withdraw_review", async move {
            let added: i64 = sqlx::query_scalar(include_str!("sql/withdraw_review.sql"))
                .bind(point)
                .bind(SOURCE)
                .bind(source_key(record, question_key))
                .fetch_one(self.0.pool())
                .await?;
            Ok(added > 0)
        })
        .await
    }

    pub async fn reviews_of(
        &self,
        point: &str,
        record: Option<i64>,
    ) -> Result<Vec<ReviewLine>, PersistError> {
        crate::metrics::time_db("decision_view_reviews", async move {
            Ok(sqlx::query_as(include_str!("sql/reviews.sql"))
                .bind(point)
                .bind(SOURCE)
                .bind(record)
                .fetch_all(self.0.pool())
                .await?)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parsed(raw: Value) -> Result<Review, serde_json::Error> {
        serde_json::from_value(raw)
    }

    fn choice() -> Question {
        Question::Choice {
            instructions: "Which one?".to_owned(),
            criteria: [("m1", "first"), ("none", "none of them")]
                .map(|(k, v)| (k.to_owned(), v.to_owned()))
                .into(),
        }
    }

    #[test]
    fn a_review_names_either_the_right_answer_or_one_that_was_wrong()
    -> Result<(), serde_json::Error> {
        let corrected = parsed(json!({
            "question_key": "which", "corrected": "none", "cause": "missing_candidate"
        }))?;
        assert_eq!(corrected.verdict, Verdict::Corrected("none".to_owned()));
        let excluded = parsed(json!({
            "question_key": "which", "excluded": "m1", "cause": "wording", "remedy": "reworded"
        }))?;
        assert_eq!(excluded.verdict, Verdict::Excluded("m1".to_owned()));
        assert!(parsed(json!({"question_key": "which", "cause": "wording"})).is_err());
        let both = json!({
            "question_key": "which", "corrected": "none", "excluded": "m1", "cause": "wording"
        });
        assert!(parsed(both).is_err());
        assert!(
            parsed(json!({"question_key": "w", "corrected": "none", "cause": "bad luck"})).is_err()
        );
        Ok(())
    }

    #[test]
    fn an_answer_that_was_never_on_offer_is_refused_with_the_ones_that_were() {
        assert_eq!(
            check(&choice(), &Verdict::Corrected("none".to_owned())),
            Ok(())
        );
        let refused = check(&choice(), &Verdict::Corrected("m7".to_owned()));
        assert_eq!(
            refused.map_err(|r| r.to_string()),
            Err("m7 is not an answer to this question; use one of m1, none".to_owned())
        );
    }
}
