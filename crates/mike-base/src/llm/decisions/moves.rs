use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

use crate::store::persistence::PersistError;

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MoveFigures {
    pub labels: i32,
    pub from_right: i32,
    pub to_right: i32,
    pub difference_low: f64,
    pub difference_high: f64,
}

impl MoveFigures {
    pub fn fault(&self) -> Option<&'static str> {
        let counted = |right: i32| (0..=self.labels).contains(&right);
        let share = |end: f64| (-1.0..=1.0).contains(&end);
        if self.labels <= 0 {
            Some("labels must be above 0")
        } else if !counted(self.from_right) || !counted(self.to_right) {
            Some("from_right and to_right must be between 0 and labels")
        } else if !share(self.difference_low)
            || !share(self.difference_high)
            || self.difference_low > self.difference_high
        {
            Some("difference_low and difference_high must be shares between -1 and 1, low first")
        } else {
            None
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct NewMove<'a> {
    pub point: &'a str,
    pub part: &'a str,
    pub from_answerer: &'a str,
    pub to_answerer: &'a str,
    pub figures: Option<MoveFigures>,
    pub source: &'a str,
}

#[derive(Debug, Clone, PartialEq, Serialize, sqlx::FromRow)]
pub struct DecisionMove {
    #[serde(skip)]
    pub point: String,
    pub part: String,
    pub from_answerer: String,
    pub to_answerer: String,
    pub labels: Option<i32>,
    pub from_right: Option<i32>,
    pub to_right: Option<i32>,
    pub difference_low: Option<f64>,
    pub difference_high: Option<f64>,
    pub source: String,
    pub moved_at: DateTime<Utc>,
}

impl super::DecisionStore<'_> {
    pub async fn insert_decision_move(&self, new: &NewMove<'_>) -> Result<(), PersistError> {
        let figures = new.figures;
        crate::metrics::time_db("insert_decision_move", async move {
            sqlx::query!(
                "INSERT INTO decisions.moves
                     (point, part, from_answerer, to_answerer, labels, from_right, to_right,
                      difference_low, difference_high, source)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
                new.point,
                new.part,
                new.from_answerer,
                new.to_answerer,
                figures.map(|f| f.labels),
                figures.map(|f| f.from_right),
                figures.map(|f| f.to_right),
                figures.map(|f| f.difference_low),
                figures.map(|f| f.difference_high),
                new.source,
            )
            .execute(self.0.pool())
            .await?;
            Ok(())
        })
        .await
    }

    pub async fn newest_decision_moves(&self) -> Result<Vec<DecisionMove>, PersistError> {
        crate::metrics::time_db("newest_decision_moves", async move {
            Ok(sqlx::query_as!(
                DecisionMove,
                "SELECT DISTINCT ON (point, part)
                        point, part, from_answerer, to_answerer, labels, from_right, to_right,
                        difference_low, difference_high, source, moved_at
                   FROM decisions.moves
                  ORDER BY point, part, moved_at DESC, id DESC"
            )
            .fetch_all(self.0.pool())
            .await?)
        })
        .await
    }
}

#[cfg(test)]
mod tests {
    use super::MoveFigures;

    #[test]
    fn figures_that_cannot_be_are_refused_with_the_reason() {
        let good = MoveFigures {
            labels: 1200,
            from_right: 946,
            to_right: 992,
            difference_low: 0.0124,
            difference_high: 0.0641,
        };
        assert_eq!(good.fault(), None);
        for bad in [
            MoveFigures { labels: 0, ..good },
            MoveFigures {
                to_right: 1201,
                ..good
            },
            MoveFigures {
                from_right: -1,
                ..good
            },
            MoveFigures {
                difference_low: 1.24,
                difference_high: 6.41,
                ..good
            },
            MoveFigures {
                difference_low: 0.07,
                ..good
            },
            MoveFigures {
                difference_high: f64::NAN,
                ..good
            },
        ] {
            assert!(bad.fault().is_some(), "{bad:?}");
        }
    }
}
