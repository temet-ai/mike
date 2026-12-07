use crate::state_store::{MemoKind, MemoView, Read};

use super::Seen;

static SEEN_BY_SESSION: MemoView<Seen> = MemoView::new(MemoKind::NoticesSeen);

pub fn seen_by(session_id: &str) -> Option<Seen> {
    match SEEN_BY_SESSION.get(session_id, "") {
        Read::Known(seen) => Some(seen.map(|seen| *seen).unwrap_or_default()),
        Read::Unknown => None,
    }
}

pub fn remember(session_id: &str, seen: Seen) {
    if seen == Seen::default() {
        SEEN_BY_SESSION.delete(session_id, "");
        return;
    }
    SEEN_BY_SESSION.put(session_id, "", seen, None);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_session_is_remembered_until_it_has_seen_nothing() {
        let session = "repeated-notices-memory-test";
        assert_eq!(seen_by(session), Some([false, false, false]));
        remember(session, [false, true, false]);
        assert_eq!(seen_by(session), Some([false, true, false]));
        assert_eq!(
            seen_by("repeated-notices-memory-other"),
            Some([false, false, false])
        );
        remember(session, Seen::default());
        assert_eq!(seen_by(session), Some([false, false, false]));
    }
}
