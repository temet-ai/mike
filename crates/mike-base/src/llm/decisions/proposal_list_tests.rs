use chrono::{Duration, TimeZone};

use super::*;
use crate::store::persistence::test_support::acquire_ephemeral_db;

fn now() -> DateTime<Utc> {
    Utc.with_ymd_and_hms(2026, 12, 20, 9, 0, 0)
        .single()
        .unwrap_or_default()
}

fn open(id: i64) -> Place {
    Place {
        decided: false,
        id,
        since: Some(now() - Duration::days(1)),
    }
}

fn ids(rows: &[Place]) -> Vec<i64> {
    rows.iter().map(|p| p.id).collect()
}

#[test]
fn arrange_without_guesses_is_oldest_first_with_the_decided_last() {
    let mut rows = vec![
        Place {
            decided: true,
            ..open(1)
        },
        open(3),
        open(2),
    ];
    let shown = arrange(&mut rows, &BTreeMap::new(), now(), |p| *p);
    assert_eq!(ids(&rows), [2, 3, 1]);
    assert_eq!(shown.len(), 2);
    assert!(
        shown
            .iter()
            .all(|s| s.ordering == OLDEST_FIRST && s.chance == 1.0)
    );
}

#[test]
fn arrange_puts_likely_accepts_first_and_a_long_wait_before_them() {
    let mut rows = vec![open(1), open(2), open(3)];
    rows[1].since = Some(now() - Duration::days(OVERDUE_DAYS));
    let guesses = BTreeMap::from([(1, 0.2), (2, 0.1), (3, 0.9)]);
    let shown = arrange(&mut rows, &guesses, now(), |p| *p);
    assert_eq!(ids(&rows), [2, 3, 1]);
    assert_eq!(shown[0].ordering, OLDEST_FIRST);
    assert_eq!(shown[1].accept, Some(0.9));
}

#[test]
fn arrange_draws_two_from_below_the_first_page_and_hides_their_guess() {
    let mut rows: Vec<Place> = (1..=30).map(open).collect();
    let guesses: BTreeMap<i64, f64> = (1..=30)
        .map(|id| (id, 1.0 - f64::from(id as i32) / 100.0))
        .collect();
    let shown = arrange(&mut rows, &guesses, now(), |p| *p);
    let drawn: Vec<&Shown> = shown.iter().filter(|s| s.ordering == SHUFFLED).collect();
    assert_eq!(drawn.len(), DRAWN);
    for s in &drawn {
        assert!((9..=10).contains(&s.position));
        assert!(s.id > 10);
        assert_eq!((s.chance, s.accept), (0.1, None));
        assert!(!visible_guesses(&shown).contains_key(&s.id));
    }
    assert_eq!(ids(&rows)[..8], [1, 2, 3, 4, 5, 6, 7, 8]);
    let mut again: Vec<Place> = (1..=30).rev().map(open).collect();
    assert_eq!(arrange(&mut again, &guesses, now(), |p| *p), shown);
    assert_eq!(ids(&again).len(), 30);
}

#[tokio::test]
async fn a_decision_made_beside_a_guess_is_marked_as_assisted() -> anyhow::Result<()> {
    let Some(db) = acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let persist = db.persist().await?;
    let shown = |id: i64, accept: Option<f64>| Shown {
        id,
        position: 1,
        ordering: if accept.is_some() {
            SUGGESTED
        } else {
            SHUFFLED
        },
        chance: 0.5,
        accept,
    };
    let list = [shown(1, Some(0.8)), shown(2, None)];
    let stored = record_impressions(&persist, "lesson", &list, &BTreeMap::new()).await?;
    assert_eq!(stored, 2);
    let again = record_impressions(&persist, "lesson", &list, &BTreeMap::new()).await?;
    assert_eq!(again, 0, "the same list within the hour is one impression");
    for id in 1..=3 {
        let written =
            observe_decision(&persist, ("lesson", id), "proposal_*", Verdict::Rejected).await?;
        assert_eq!(written, 1);
    }
    let seen: Vec<(String, bool, bool, String)> = sqlx::query_as(
        "SELECT item_key, assisted, partial, value FROM decisions.evidence ORDER BY item_key",
    )
    .fetch_all(persist.pool())
    .await?;
    let expected = |id: i64, assisted: bool, partial: bool| {
        (
            item_key("lesson", id),
            assisted,
            partial,
            "reject".to_owned(),
        )
    };
    assert_eq!(
        seen,
        [
            expected(1, true, false),
            expected(2, false, false),
            expected(3, false, true)
        ]
    );
    persist.pool().close().await;
    db.cleanup().await
}
