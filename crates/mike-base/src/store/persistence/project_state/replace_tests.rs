use super::{BATCH_REQUEST_ROWS, BATCH_SESSIONS, Move, batches};

fn moves(rows: &[i64]) -> Vec<Move> {
    rows.iter()
        .enumerate()
        .map(|(n, rows)| Move {
            session_id: i64::try_from(n).unwrap_or(i64::MAX),
            expected: None,
            winner: None,
            request_rows: *rows,
        })
        .collect()
}

fn sizes(rows: &[i64]) -> Vec<usize> {
    batches(moves(rows)).iter().map(Vec::len).collect()
}

#[test]
fn batches_close_at_fifty_sessions() {
    assert_eq!(BATCH_SESSIONS, 50);
    assert_eq!(sizes(&[0; 120]), vec![50, 50, 20]);
}

#[test]
fn batches_close_at_two_thousand_request_rows() {
    assert_eq!(BATCH_REQUEST_ROWS, 2_000);
    assert_eq!(sizes(&[700; 5]), vec![2, 2, 1]);
    assert_eq!(sizes(&[1_000, 1_000, 1]), vec![2, 1]);
    assert_eq!(sizes(&[1_500, 1_500, 1_500]), vec![1, 1, 1]);
}

#[test]
fn a_session_over_two_thousand_rows_is_its_own_batch() {
    assert_eq!(sizes(&[2_500, 10]), vec![1, 1]);
    assert_eq!(sizes(&[10, 2_500, 10]), vec![1, 1, 1]);
    assert_eq!(sizes(&[2_500]), vec![1]);
}

#[test]
fn batches_keep_every_move_in_order() {
    let ids: Vec<i64> = batches(moves(&[700; 7]))
        .into_iter()
        .flatten()
        .map(|planned| planned.session_id)
        .collect();
    assert_eq!(ids, (0..7).collect::<Vec<_>>());
    assert!(batches(Vec::new()).is_empty());
}
