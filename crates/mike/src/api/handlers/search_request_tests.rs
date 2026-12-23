use serde_json::{Value, json};

use super::search_session::search_session_test_support::*;
use super::*;

const PREFIX: &str = "marker-4b7e";

fn sent(text: &str) -> String {
    json!({"system": text}).to_string()
}

fn answered(text: &str) -> String {
    json!({"content": [
        {"type": "tool_use", "name": "Write", "input": {"content": text}}
    ]})
    .to_string()
}

fn matched_sources(answer: &Value) -> Vec<(String, String)> {
    answer["matches"]
        .as_array()
        .map(|matches| {
            matches
                .iter()
                .map(|m| {
                    let after = m["after"].as_str().unwrap_or_default();
                    (
                        m["source"].as_str().unwrap_or_default().to_owned(),
                        after.chars().take(5).collect(),
                    )
                })
                .collect()
        })
        .unwrap_or_default()
}

fn pair(source: &str, after: &str) -> (String, String) {
    (source.to_owned(), after.to_owned())
}

async fn hold(fx: &Fixture, request: InterceptedRequest) -> anyhow::Result<()> {
    let persist = fx
        .state
        .persist()
        .ok_or_else(|| anyhow::anyhow!("fixture state has no persistence"))?;
    persist.hold_request_row(request.id);
    fx.state.store.write().await.insert(request);
    Ok(())
}

#[test]
fn share_cap_crowded_sides_split_it_and_spare_room_goes_to_the_other() {
    assert_eq!(share_cap(50, [50, 50]), [25, 25]);
    assert_eq!(share_cap(50, [50, 10]), [40, 10]);
    assert_eq!(share_cap(50, [10, 50]), [10, 40]);
    assert_eq!(share_cap(50, [3, 4]), [3, 4]);
    assert_eq!(share_cap(3, [3, 3]), [2, 1]);
    assert_eq!(share_cap(1, [1, 1]), [1, 0]);
    assert_eq!(share_cap(1, [0, 1]), [0, 1]);
    assert_eq!(share_cap(1, [1, 0]), [1, 0]);
}

#[tokio::test]
async fn request_scope_without_a_source_finds_what_was_sent_and_what_was_answered()
-> anyhow::Result<()> {
    let Some(mut fx) = fixture().await? else {
        return Ok(());
    };
    let id = fx
        .add_request(&sent(&format!("{PREFIX}-sent {PREFIX}-sent")))
        .await?;
    fx.add_response(id, &answered(&format!("{PREFIX}-back {PREFIX}-back")))
        .await?;

    let both = run_find(&fx.state, json!({"needle": PREFIX, "request_id": id})).await?;
    let capped = run_find(
        &fx.state,
        json!({"needle": PREFIX, "request_id": id, "max_matches": 2}),
    )
    .await?;

    let labelled = [
        pair("request", "-sent"),
        pair("request", "-sent"),
        pair("response", "-back"),
        pair("response", "-back"),
    ];
    assert_eq!(matched_sources(&both), labelled, "{both}");
    assert_eq!(both["full_match_count"], json!(4), "{both}");
    assert_eq!(both["matches_truncated"], json!(false), "{both}");
    assert_eq!(both["scan_complete"], json!(true), "{both}");
    assert!(both.get("coverage_note").is_none(), "{both}");
    assert_eq!(
        matched_sources(&capped),
        [pair("request", "-sent"), pair("response", "-back")],
        "{capped}"
    );
    assert_eq!(capped["full_match_count"], json!(4), "{capped}");
    assert_eq!(capped["matches_truncated"], json!(true), "{capped}");
    fx.finish().await
}

#[tokio::test]
async fn request_scope_with_a_named_source_searches_that_side_alone() -> anyhow::Result<()> {
    let Some(mut fx) = fixture().await? else {
        return Ok(());
    };
    let id = fx.add_request(&sent(&format!("{PREFIX}-sent"))).await?;
    fx.add_response(id, &answered(&format!("{PREFIX}-back")))
        .await?;

    for (source, after) in [("request", "-sent"), ("response", "-back")] {
        let answer = run_find(
            &fx.state,
            json!({"needle": PREFIX, "request_id": id, "source": source}),
        )
        .await?;
        assert_eq!(matched_sources(&answer), [pair(source, after)], "{answer}");
        assert_eq!(answer["full_match_count"], json!(1), "{answer}");
        assert!(answer.get("scan_complete").is_none(), "{answer}");
    }
    fx.finish().await
}

#[tokio::test]
async fn request_scope_with_a_response_still_in_flight_reports_it_as_not_searched()
-> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };
    let answered_only = format!("{PREFIX}-back");
    let mut request = crate::store::tests::make_test_request(None, &fx.session_uuid);
    let id = request.id.as_u64();
    request.request_body = Some(sent(&format!("{PREFIX}-sent")).into());
    request.status = RequestStatus::Pending;
    hold(&fx, request.clone()).await?;

    let hit = run_find(&fx.state, json!({"needle": PREFIX, "request_id": id})).await?;
    let miss = run_find(
        &fx.state,
        json!({"needle": answered_only, "request_id": id}),
    )
    .await?;
    let named = run_find(
        &fx.state,
        json!({"needle": PREFIX, "request_id": id, "source": "request_sent"}),
    )
    .await?;
    request.status = RequestStatus::Complete;
    hold(&fx, request.clone()).await?;
    let unwritten = run_find(&fx.state, json!({"needle": PREFIX, "request_id": id})).await?;
    request.response_body = Some(answered(&answered_only).into());
    hold(&fx, request).await?;
    let arrived = run_find(&fx.state, json!({"needle": PREFIX, "request_id": id})).await?;

    assert_eq!(matched_sources(&hit), [pair("request", "-sent")], "{hit}");
    assert_eq!(hit["matches"][0]["session_id"], json!(fx.session_uuid));
    assert_eq!(
        matched_sources(&named),
        [pair("request_sent", "-sent")],
        "{named}"
    );
    for answer in [&hit, &miss, &unwritten] {
        assert_eq!(answer["scan_complete"], json!(false), "{answer}");
        assert_eq!(answer["full_match_count"], json!(null), "{answer}");
        let note = answer["coverage_note"].as_str().unwrap_or_default();
        assert!(note.contains("pending and was not searched"), "{answer}");
    }
    assert_eq!(miss["matches"], json!([]), "{miss}");
    assert_eq!(
        matched_sources(&arrived),
        [pair("request", "-sent"), pair("response", "-back")],
        "{arrived}"
    );
    assert_eq!(arrived["scan_complete"], json!(true), "{arrived}");
    assert!(arrived.get("coverage_note").is_none(), "{arrived}");
    fx.finish().await
}

#[tokio::test]
async fn request_scope_without_a_stored_response_says_there_was_nothing_to_search()
-> anyhow::Result<()> {
    let Some(mut fx) = fixture().await? else {
        return Ok(());
    };
    let failed = fx.add_request(&sent("nothing here")).await?;
    let left_pending = fx.add_request(&sent("nothing here")).await?;
    sqlx::query(
        "UPDATE requests.requests r SET status_id = s.id
           FROM requests.statuses s WHERE s.code = 'pending' AND r.id = $1",
    )
    .bind(left_pending)
    .execute(fx.pool()?)
    .await?;

    for id in [failed, left_pending] {
        let answer = run_find(&fx.state, json!({"needle": PREFIX, "request_id": id})).await?;
        assert_eq!(answer["full_match_count"], json!(0), "{answer}");
        assert_eq!(answer["scan_complete"], json!(true), "{answer}");
        let note = answer["coverage_note"].as_str().unwrap_or_default();
        assert!(note.contains("no response body is stored"), "{answer}");
    }
    fx.finish().await
}

#[tokio::test]
async fn request_scope_unknown_request_is_not_found() -> anyhow::Result<()> {
    let Some(fx) = fixture().await? else {
        return Ok(());
    };

    for query in [
        json!({"needle": PREFIX, "request_id": 987_654_321_u64}),
        json!({"needle": PREFIX, "request_id": 987_654_321_u64, "source": "response"}),
    ] {
        let outcome = run_find(&fx.state, query).await;
        let error = outcome.err().map(|e| e.to_string()).unwrap_or_default();
        assert!(error.contains("404"), "{error}");
        assert!(error.contains("987654321 not found"), "{error}");
    }
    fx.finish().await
}

#[tokio::test]
async fn pattern_needle_matches_as_plain_text_and_an_empty_answer_says_so() -> anyhow::Result<()> {
    let Some(mut fx) = fixture().await? else {
        return Ok(());
    };
    let id = fx.add_request(&sent("step one [PASS] clip.MOV")).await?;
    fx.add_response(id, &answered("done")).await?;

    let literal = run_find(&fx.state, json!({"needle": "[PASS]", "request_id": id})).await?;
    let pattern = run_find(&fx.state, json!({"needle": r"\.MOV", "request_id": id})).await?;
    let plain = run_find(&fx.state, json!({"needle": "absent", "request_id": id})).await?;
    let in_session = fx.find(json!({"needle": "one|two"})).await?;

    assert_eq!(literal["full_match_count"], json!(1), "{literal}");
    assert!(literal.get("needle_note").is_none(), "{literal}");
    for answer in [&pattern, &in_session] {
        assert_eq!(answer["matches"], json!([]), "{answer}");
        let note = answer["needle_note"].as_str().unwrap_or_default();
        assert!(
            note.contains("nothing was matched as a pattern"),
            "{answer}"
        );
    }
    assert!(plain.get("needle_note").is_none(), "{plain}");
    fx.finish().await
}

#[tokio::test]
async fn pattern_needle_echoed_only_by_an_earlier_search_call_keeps_the_pattern_note()
-> anyhow::Result<()> {
    let Some(mut fx) = fixture().await? else {
        return Ok(());
    };
    let id = fx.add_request("{}").await?;
    let earlier = json!({"type": "tool_use", "id": "toolu_echo1", "name": "mcp__mike__find_text",
                         "input": {"needle": "one|two"}});
    fx.add_message(id, 0, &json!({"role": "assistant", "content": [earlier]}))
        .await?;

    let answer = fx.find(json!({"needle": "one|two"})).await?;

    assert_eq!(answer["matches"], json!([]), "{answer}");
    assert_eq!(answer["own_search_matches_skipped"], json!(1), "{answer}");
    assert!(answer["needle_note"].is_string(), "{answer}");
    fx.finish().await
}

#[tokio::test]
async fn pattern_needle_found_only_in_skipped_text_gets_no_pattern_note() -> anyhow::Result<()> {
    let Some(mut fx) = fixture().await? else {
        return Ok(());
    };
    let id = fx.add_request("{}").await?;
    let reminder = "<system-reminder>step one [PASS]</system-reminder>";
    fx.add_message(id, 0, &json!({"role": "user", "content": reminder}))
        .await?;

    let answer = fx.find(json!({"needle": "[PASS]"})).await?;

    assert_eq!(answer["matches"], json!([]), "{answer}");
    assert_eq!(answer["reminder_matches_skipped"], json!(1), "{answer}");
    assert!(answer.get("needle_note").is_none(), "{answer}");
    fx.finish().await
}
