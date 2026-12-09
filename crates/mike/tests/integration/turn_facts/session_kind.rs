use mike::dossier::probe_point::remember_verdict_for_test;
use mike::store::persistence::operator_turns::eligibility::eligible_without_verdict;

use super::resolution::{build, message};
use super::{Fixture, fixture};

async fn kind_of(f: &Fixture) -> anyhow::Result<(Option<String>, Option<String>)> {
    Ok(
        sqlx::query_as("SELECT kind, kind_rule FROM sessions.sessions WHERE id = $1")
            .bind(f.session_id)
            .fetch_one(f.handle.pool())
            .await?,
    )
}

async fn classes(f: &Fixture) -> anyhow::Result<Vec<(String, String)>> {
    Ok(sqlx::query_as(
        "SELECT DISTINCT session_class, session_class_rule FROM memory.turn_facts
          WHERE session_id = $1",
    )
    .bind(f.session_id)
    .fetch_all(f.handle.pool())
    .await?)
}

async fn judge_eligible(f: &Fixture) -> anyhow::Result<i64> {
    let sql = format!(
        "SELECT count(*) {} AND t.session_id = $2",
        eligible_without_verdict()
    );
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(0_i64)
        .bind(f.session_id)
        .fetch_one(f.handle.pool())
        .await?)
}

fn pair(kind: &str, rule: &str) -> (Option<String>, Option<String>) {
    (Some(kind.to_owned()), Some(rule.to_owned()))
}

fn class(class: &str, rule: &str) -> Vec<(String, String)> {
    vec![(class.to_owned(), rule.to_owned())]
}

#[tokio::test]
async fn kind_probe_then_negative_verdict_falls_back() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    sqlx::query(
        "UPDATE sessions.sessions
            SET flow_capture_version = 1, flow_admitted_at = now(), flow_producer = 'mike',
                flow_hook_event_name = 'capture', flow_start_source = 'capture'
          WHERE id = $1",
    )
    .bind(f.session_id)
    .execute(f.handle.pool())
    .await?;
    message(&f, 9300, 0, "Reply with exactly the word ready", Some(100)).await?;
    message(
        &f,
        9301,
        100,
        "now add the retry to the http client",
        Some(200),
    )
    .await?;

    build(&f).await?;
    assert_eq!(kind_of(&f).await?, pair("print", "probe"));
    assert_eq!(classes(&f).await?, class("synthetic", "probe"));
    assert_eq!(judge_eligible(&f).await?, 0);

    remember_verdict_for_test(f.session_id, false);
    build(&f).await?;
    assert_eq!(kind_of(&f).await?, pair("interactive", "probe_rejected"));
    assert_eq!(classes(&f).await?, class("operator", "probe_rejected"));
    assert!(
        judge_eligible(&f).await? > 0,
        "the turn judge must see the rejected probe as an operator session"
    );
    f.db.cleanup().await?;
    Ok(())
}

#[tokio::test]
async fn turn_facts_write_for_null_kind_session_classifies_first() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    message(
        &f,
        9310,
        0,
        "please add a retry to the http client",
        Some(100),
    )
    .await?;
    message(&f, 9311, 100, "and then add the docs", Some(200)).await?;
    assert_eq!(kind_of(&f).await?, (None, None));

    build(&f).await?;

    let (Some(kind), Some(rule)) = kind_of(&f).await? else {
        anyhow::bail!("the dossier wrote turn facts without first writing the session's kind");
    };
    let mismatched: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM memory.turn_facts tf
           JOIN sessions.sessions s ON s.id = tf.session_id
          WHERE tf.session_id = $1
            AND (tf.session_class IS DISTINCT FROM sessions.session_class_of(s.kind)
                 OR tf.session_class_rule IS DISTINCT FROM s.kind_rule)",
    )
    .bind(f.session_id)
    .fetch_one(f.handle.pool())
    .await?;
    assert_eq!(mismatched, 0, "kind {kind}, rule {rule}");
    assert_eq!(classes(&f).await?.len(), 1);
    f.db.cleanup().await?;
    Ok(())
}
