use super::*;

fn route(runs_on: Option<&str>) -> CallRoute {
    CallRoute {
        runs_on: runs_on.map(str::to_owned),
        runs_locally: false,
        skipped: Vec::new(),
        fallback_limit: 60,
    }
}

fn window(used: u32) -> FallbackWindow {
    FallbackWindow {
        limit: 60,
        used,
        wait_secs: 0,
        next_call_at: None,
    }
}

#[test]
fn claim_size_never_exceeds_the_fallback_calls_left() {
    let route = route(Some("google/fallback"));
    for (slots, used, expected) in [
        (4, 0, Ok(4)),
        (4, 57, Ok(3)),
        (2, 57, Ok(2)),
        (4, 59, Ok(1)),
        (4, 60, Err(Skip::CallLimitReached)),
        (4, 75, Err(Skip::CallLimitReached)),
    ] {
        assert_eq!(
            claimable(slots, &route, Some(&window(used))),
            expected,
            "{slots} slots, {used} used"
        );
    }
}

#[test]
fn claim_size_ignores_the_allowance_when_the_local_model_runs() {
    assert_eq!(claimable(4, &route(Some("local/model")), None), Ok(4));
}

#[test]
fn claim_size_with_every_model_paused_claims_nothing() {
    assert_eq!(claimable(4, &route(None), None), Err(Skip::BreakerOpen));
}
