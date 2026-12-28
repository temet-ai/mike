use serde_json::json;

use super::super::test_support::DecisionsFixture;
use super::db_tests::{decide, facts, layer, owing, said_done, stub};
use super::*;

fn said_done_again() -> StopRequest {
    StopRequest {
        stop_hook_active: true,
        ..said_done()
    }
}

#[tokio::test]
async fn answer_without_a_decision_only_a_missing_report_is_sent_back_and_only_once()
-> anyhow::Result<()> {
    let Some(fx) = DecisionsFixture::boot(json!({})).await? else {
        return Ok(());
    };
    for server in [
        stub(500, json!({})).await,
        stub(200, json!({"answers": 3})).await,
    ] {
        let (decisions, _) = layer(&server, &fx, true)?;
        let owes_nothing = decide(&decisions, Mode::On, (facts(0), said_done()), &fx).await;
        assert_eq!(owes_nothing, Decision::LetThrough);
        let first = decide(&decisions, Mode::On, (owing(), said_done()), &fx).await;
        assert_eq!(first, Decision::PushBack);
        let second = decide(&decisions, Mode::On, (owing(), said_done_again()), &fx).await;
        assert_eq!(second, Decision::LetThrough);
    }
    fx.finish().await
}
