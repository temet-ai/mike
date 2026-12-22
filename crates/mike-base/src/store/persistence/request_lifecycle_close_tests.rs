use super::AbortCause;

#[test]
fn abort_cause_messages_are_distinct_per_cause() {
    let messages = [
        AbortCause::ClientCancelled.error_message(),
        AbortCause::UpstreamFailed.error_message(),
        AbortCause::StreamCutShort.error_message(),
        AbortCause::ProxyShutdown.error_message(),
    ];
    for (i, a) in messages.iter().enumerate() {
        for b in &messages[i + 1..] {
            assert_ne!(a, b);
        }
    }
}
