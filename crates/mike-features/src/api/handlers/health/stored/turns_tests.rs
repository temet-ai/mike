use super::*;

fn at(secs: i64) -> chrono::DateTime<chrono::Utc> {
    chrono::DateTime::from_timestamp(1_700_000_000 + secs, 0).unwrap_or_default()
}

fn counts(closed: i64, open: i64) -> TurnCounts {
    TurnCounts {
        closed_unembedded: Some(closed),
        open_unembedded: Some(open),
    }
}

fn mark(newest_capture: i64, writes: u64, read_at: i64) -> TurnsMark {
    TurnsMark {
        newest_capture: Some(at(newest_capture)),
        writes,
        read_at: at(read_at),
    }
}

fn read_once(newest_capture: i64, writes: u64, read_at: i64) -> StoredSections {
    StoredSections::default().renewed(
        Readings {
            turns: Some(counts(3, 1)),
            turns_through: Some(mark(newest_capture, writes, read_at)),
            ..Readings::default()
        },
        at(read_at),
    )
}

#[test]
fn turns_with_nothing_stored_query() {
    assert_eq!(
        plan_turns_read(&StoredSections::default(), Some(at(100)), 0, at(160)),
        TurnsRead::Query
    );
}

#[test]
fn turns_unchanged_capture_and_writes_keep_the_reading() {
    let stored = read_once(100, 7, 100);
    assert_eq!(
        plan_turns_read(&stored, Some(at(100)), 7, at(160)),
        TurnsRead::Keep(counts(3, 1), mark(100, 7, 100))
    );
}

#[test]
fn turns_new_capture_or_local_turn_write_queries() {
    let stored = read_once(100, 7, 100);
    assert_eq!(
        plan_turns_read(&stored, Some(at(101)), 7, at(160)),
        TurnsRead::Query
    );
    assert_eq!(
        plan_turns_read(&stored, Some(at(100)), 8, at(160)),
        TurnsRead::Query
    );
}

#[test]
fn turns_reading_older_than_max_age_queries() {
    let stored = read_once(100, 7, 100);
    assert_eq!(
        plan_turns_read(&stored, Some(at(100)), 7, at(100 + TURNS_MAX_AGE_SECS)),
        TurnsRead::Query
    );
}

#[test]
fn turns_partial_read_leaves_no_mark_and_queries_again() {
    let partial = TurnCounts {
        closed_unembedded: Some(3),
        open_unembedded: None,
    };
    assert_eq!(complete_mark(Some(partial), mark(100, 7, 100)), None);
    assert_eq!(complete_mark(None, mark(100, 7, 100)), None);
    let stored = StoredSections::default().renewed(
        Readings {
            turns: Some(partial),
            turns_through: complete_mark(Some(partial), mark(100, 7, 100)),
            ..Readings::default()
        },
        at(100),
    );
    assert_eq!(
        plan_turns_read(&stored, Some(at(100)), 7, at(160)),
        TurnsRead::Query
    );
}

#[test]
fn turns_refreshes_with_no_change_query_once_per_max_age() {
    let mut stored = read_once(100, 7, 100);
    let mut queries = 0;
    for tick in 1..=60 {
        let now = at(100 + tick * 60);
        let (turns, through) = match plan_turns_read(&stored, Some(at(100)), 7, now) {
            TurnsRead::Query => {
                queries += 1;
                (Some(counts(3, 1)), Some(mark(100, 7, 100 + tick * 60)))
            }
            TurnsRead::Keep(kept, through) => (Some(kept), Some(through)),
        };
        stored = stored.renewed(
            Readings {
                turns,
                turns_through: through,
                ..Readings::default()
            },
            now,
        );
    }
    assert_eq!(queries, 60 * 60 / TURNS_MAX_AGE_SECS);
}
