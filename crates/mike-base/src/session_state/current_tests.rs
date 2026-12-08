use chrono::Utc;

use super::*;
use crate::session_state::contexts::ContextCause;

#[test]
fn summary_is_new_only_until_the_same_summary_is_remembered() {
    let session = uuid::Uuid::new_v4().to_string();
    let summary = [7u8; 32];
    assert!(summary_is_new(&session, &summary));
    remember(
        &session,
        ContextRow {
            id: 1,
            began_at: Utc::now(),
            cause: ContextCause::Compacted,
            summary_sha256: Some(summary.to_vec()),
        },
    );
    assert!(!summary_is_new(&session, &summary));
    assert!(summary_is_new(&session, &[8u8; 32]));
    assert!(known(&session));
}
