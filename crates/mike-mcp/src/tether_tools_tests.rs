use std::collections::BTreeSet;

use serde_json::json;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

use super::*;
use crate::tools::tools_for_profile;

const SESSION: &str = "11111111-1111-4111-8111-111111111111";

fn names(tools: Vec<Tool>) -> BTreeSet<String> {
    tools.into_iter().map(|t| t.name.to_string()).collect()
}

async fn mike_answers(groups: serde_json::Value) -> MockServer {
    let mock = MockServer::start().await;
    Mock::given(method("GET"))
        .and(path(format!("/api/sessions/{SESSION}/client-tools")))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!({ "groups": groups })))
        .mount(&mock)
        .await;
    mock
}

async fn listed(mock: &MockServer, profile: Profile, tether: bool) -> BTreeSet<String> {
    let client = InspectClient::new(mock.uri());
    let given = groups(&client, profile, Some(SESSION), tether).await;
    names(without_doubles(tools_for_profile(profile), &given))
}

#[test]
fn installed_in_finds_tether_by_its_folder_name() {
    assert!(installed_in(Some(
        "/h/.claude/mods/mods:/h/.claude/mods/tether"
    )));
    assert!(installed_in(Some("/h/.claude/mods/tether/")));
    assert!(!installed_in(Some("/h/tether/mods/other")));
    assert!(!installed_in(Some("")));
    assert!(!installed_in(None));
}

#[tokio::test]
async fn a_session_with_tether_is_not_offered_the_tools_tether_gives_it() {
    let mock = mike_answers(json!(["mail_tools", "thread_tools"])).await;
    let all = names(tools_for_profile(Profile::Core));
    let left_out: BTreeSet<String> = all
        .difference(&listed(&mock, Profile::Core, true).await)
        .cloned()
        .collect();
    assert_eq!(
        left_out.iter().map(String::as_str).collect::<Vec<_>>(),
        vec![
            "ack_session_message",
            "record_lesson",
            "send_session_message",
            "work_thread_checkpoint",
            "work_thread_get",
            "work_thread_list",
        ]
    );
}

#[tokio::test]
async fn a_session_whose_tether_named_only_mail_keeps_the_thread_tools() {
    let mock = mike_answers(json!(["mail_tools"])).await;
    let listed = listed(&mock, Profile::Core, true).await;
    assert!(listed.contains("work_thread_get") && listed.contains("record_lesson"));
    assert!(!listed.contains("send_session_message"));
}

#[tokio::test]
async fn a_session_without_tether_is_offered_everything_and_nobody_is_asked() -> anyhow::Result<()>
{
    let mock = mike_answers(json!(["mail_tools", "thread_tools"])).await;
    let all = names(tools_for_profile(Profile::Core));
    assert_eq!(listed(&mock, Profile::Core, false).await, all);
    let asked = mock.received_requests().await.unwrap_or_default();
    assert!(asked.is_empty());
    Ok(())
}

#[tokio::test]
async fn a_tether_that_says_nothing_or_a_mike_that_fails_leaves_everything() {
    let all = names(tools_for_profile(Profile::Core));
    let silent = mike_answers(json!([])).await;
    assert_eq!(listed(&silent, Profile::Core, true).await, all);
    let older_mike = MockServer::start().await;
    assert_eq!(listed(&older_mike, Profile::Core, true).await, all);
}

#[tokio::test]
async fn a_fleet_seat_keeps_the_fixed_list_of_its_role() {
    let mock = mike_answers(json!(["mail_tools", "thread_tools"])).await;
    for seat in [
        Profile::Worker,
        Profile::Coordinator,
        Profile::Retrospective,
    ] {
        assert_eq!(
            listed(&mock, seat, true).await,
            names(tools_for_profile(seat))
        );
    }
}
