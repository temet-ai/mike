use serde::{Deserialize, Serialize};

use crate::state_store::{MemoKind, MemoView, Read};

use super::Seen;

const LAST_ASKED: &str = "last_asked";

static SEEN_BY_SESSION: MemoView<Seen> = MemoView::new(MemoKind::NoticesSeen);
static SEEN_WHEN_ASKED: MemoView<Asked> = MemoView::new(MemoKind::NoticesSeen);

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Asked {
    previous_message_id: String,
    seen: Seen,
}

pub fn seen_at(session_id: &str, previous_message_id: Option<&str>) -> Option<Seen> {
    let now = seen_by(session_id)?;
    let asked_before = match SEEN_WHEN_ASKED.get(session_id, LAST_ASKED) {
        Read::Known(asked) => asked,
        Read::Unknown => None,
    };
    Some(
        asked_before
            .filter(|asked| previous_message_id == Some(asked.previous_message_id.as_str()))
            .map_or(now, |asked| asked.seen),
    )
}

pub fn remember_asked(session_id: &str, previous_message_id: Option<&str>, seen: Seen) {
    let Some(previous_message_id) = previous_message_id else {
        return;
    };
    let asked = Asked {
        previous_message_id: previous_message_id.to_owned(),
        seen,
    };
    SEEN_WHEN_ASKED.put(session_id, LAST_ASKED, asked, None);
}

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
