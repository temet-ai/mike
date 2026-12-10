use super::*;

fn key(n: u8) -> TakeKey {
    TakeKey {
        source: "proxy-self-identity".to_owned(),
        sha256: format!("{n:064}"),
    }
}

fn session() -> String {
    uuid::Uuid::new_v4().to_string()
}

#[test]
fn keep_twice_keeps_the_first_take() {
    let id = session();
    assert!(keep(&id, "t", Utc::now(), vec![key(1)]));
    assert!(!keep(&id, "t", Utc::now(), vec![key(2)]));
    assert!(pending_source(&id, "proxy-self-identity"));
}

#[test]
fn cut_of_every_key_settles_the_take() {
    let id = session();
    keep(&id, "t", Utc::now(), vec![key(1), key(2)]);
    cut(&id, "t", vec![key(1), key(2)], Utc::now());
    assert!(!has_pending(&id));
}

#[test]
fn cut_before_keep_is_ignored() {
    let id = session();
    assert!(!cut(&id, "t", vec![key(1)], Utc::now()));
    assert!(!has_pending(&id));
}

#[test]
fn pending_source_other_source_is_not_held() {
    let id = session();
    keep(&id, "t", Utc::now(), vec![key(1)]);
    assert!(!pending_source(&id, "memory-keeper"));
}
