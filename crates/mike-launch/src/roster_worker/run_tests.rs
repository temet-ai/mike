use super::*;

fn refused(error: LlmError) -> Option<i32> {
    match Stop::from(error) {
        Stop::Refused { reason, wait_secs } => {
            assert!(reason.starts_with("shared_refusal: "), "{reason}");
            Some(wait_secs)
        }
        Stop::Failed(_) => None,
    }
}

#[test]
fn stop_from_every_shared_refusal_costs_no_attempt() {
    let unavailable = LlmError::ProviderUnavailable {
        model: "m".to_owned(),
        provider: "p",
        missing: "x".to_owned(),
    };
    let usage_limit = LlmError::UsageLimited {
        ran: true,
        wait_secs: 7200,
        message: "x".to_owned(),
    };
    let spend = LlmError::SpendCeilingExceeded {
        spent_usd: 1.0,
        share_usd: 1.0,
        ceiling_usd: 1.0,
    };
    for (error, wait) in [
        (
            LlmError::FallbackAllowanceUsed {
                limit: 60,
                wait_secs: 601,
            },
            601,
        ),
        (
            LlmError::CeilingExceeded {
                limit: 600,
                window_secs: 3600,
            },
            3600,
        ),
        (LlmError::RateLimited { limit: 30 }, 60),
        (unavailable, 60),
        (usage_limit, 7200),
        (
            LlmError::OutOfCredit {
                scope: "s".to_owned(),
            },
            900,
        ),
        (spend, 300),
    ] {
        let text = error.to_string();
        assert_eq!(refused(error), Some(wait), "{text}");
    }
}

#[test]
fn stop_from_a_session_cap_costs_no_attempt_and_is_not_called_shared() {
    let stop = Stop::from(LlmError::SessionCapReached {
        session_id: 1,
        calls: 9,
        cap: 9,
    });
    assert!(
        matches!(&stop, Stop::Refused { reason, wait_secs: 300 } if reason.starts_with("session_refusal: ")),
        "{stop:?}"
    );
}

#[test]
fn stop_from_a_failed_call_counts_as_an_attempt() -> anyhow::Result<()> {
    let Err(schema) = serde_json::from_str::<bool>("{}") else {
        anyhow::bail!("an object parsed as a bool");
    };
    for error in [
        LlmError::Timeout,
        LlmError::Http { status: 429 },
        LlmError::Schema(schema),
        LlmError::Transport("reset".to_owned()),
        LlmError::OutputTruncated {
            max_output_tokens: 1,
        },
    ] {
        let text = error.to_string();
        assert_eq!(Stop::from(error), Stop::Failed(text));
    }
    Ok(())
}
