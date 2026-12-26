use crate::store::models::{InterceptedRequest, RequestId};
use crate::store::persistence::{HeldPolicy, PersistHandle, test_support};

const TYPED_INTO: &str = "claude-cli/2.1.400 (external, cli)";
const PRINT_RUN: &str = "claude-cli/2.1.400 (external, sdk-cli)";
const MID_TURN: &str = "The user sent a new message while you were working:";
const MID_TURN_END: &str = "This is how Claude Code surfaces messages the user sends mid-turn. Address the message above as you continue this turn.";

struct Session<'a> {
    handle: &'a PersistHandle,
    uuid: uuid::Uuid,
    user_agent: &'a str,
    origin: Option<String>,
}

struct Prompt {
    id: u64,
    turn_origin: &'static str,
    in_loop: bool,
    text: String,
}

fn first(id: u64, text: &str) -> Prompt {
    Prompt {
        id,
        turn_origin: "primary_first",
        in_loop: false,
        text: text.to_owned(),
    }
}

fn later(id: u64, text: &str) -> Prompt {
    Prompt {
        turn_origin: "primary",
        ..first(id, text)
    }
}

fn mid_turn(id: u64, words: &str) -> Prompt {
    Prompt {
        in_loop: true,
        ..later(id, &format!("{MID_TURN}\n{words}\n\n{MID_TURN_END}"))
    }
}

impl<'a> Session<'a> {
    fn new(handle: &'a PersistHandle, user_agent: &'a str) -> Self {
        Self {
            handle,
            uuid: uuid::Uuid::new_v4(),
            user_agent,
            origin: None,
        }
    }

    fn launched_by(mut self, launcher: &str) -> Self {
        self.origin = Some(format!(
            "launcher={launcher}; issue=temet-ai/mike#696; session={}",
            self.uuid
        ));
        self
    }

    fn request(&self, prompt: &Prompt) -> InterceptedRequest {
        let mut req = crate::store::tests::make_test_request(
            Some(RequestId::from_raw(prompt.id)),
            &self.uuid.to_string(),
        );
        req.turn_origin = prompt.turn_origin.into();
        req.is_tool_loop = prompt.in_loop;
        if prompt.in_loop {
            req.turn_type = "tool_loop".into();
        }
        req.human_prompt = prompt.text.clone();
        req.last_user_message = prompt.text.clone();
        req.request_headers = vec![("user-agent".into(), self.user_agent.into())];
        if let Some(origin) = &self.origin {
            req.request_headers
                .push(("x-session-origin".into(), origin.clone()));
        }
        req.completed_at = Some(req.created_at);
        req
    }

    async fn launched_by_spawn(&self, with_brief: bool) -> anyhow::Result<()> {
        sqlx::query(
            "INSERT INTO launch.launches (session_uuid, backend, folder, prompt_present)
             VALUES ($1, 'herdr', '/srv/launcher-turns', $2)",
        )
        .bind(self.uuid)
        .bind(with_brief)
        .execute(&self.handle.pool)
        .await?;
        Ok(())
    }

    async fn opened_by(&self, prompts: &[Prompt]) -> anyhow::Result<Vec<(i64, String)>> {
        for prompt in prompts {
            self.handle
                .record_request(&self.request(prompt), HeldPolicy::WriteNow)
                .await?;
        }
        Ok(sqlx::query_as(
            "SELECT t.start_request_id, t.opened_by
               FROM memory.operator_turns t
               JOIN sessions.sessions s ON s.id = t.session_id
              WHERE s.session_uuid = $1
              ORDER BY t.start_request_id",
        )
        .bind(self.uuid)
        .fetch_all(&self.handle.pool)
        .await?)
    }
}

fn turns(expected: &[(i64, &str)]) -> Vec<(i64, String)> {
    expected
        .iter()
        .map(|(id, by)| (*id, (*by).to_owned()))
        .collect()
}

#[tokio::test]
async fn launcher_prompts_open_launcher_turns_and_a_persons_stay_operator() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;

    let print = Session::new(&handle, PRINT_RUN);
    let asked = print
        .opened_by(&[
            first(696_101, "How many turns did this session have?"),
            later(696_102, "And how many were corrected?"),
        ])
        .await?;
    assert_eq!(
        asked,
        turns(&[(696_101, "launcher"), (696_102, "launcher")])
    );

    let stage = Session::new(&handle, TYPED_INTO).launched_by("temet_work");
    let staged = stage
        .opened_by(&[
            first(
                696_201,
                "Build temet-ai/mike issue #696 and open a pull request",
            ),
            later(696_202, "please also fix the docs while you are there"),
            later(
                696_203,
                "TemeT: from plan (session 9f2c) about #696: the plan passed",
            ),
            later(696_204, "<task-notification>build done</task-notification>"),
            mid_turn(696_205, "TemeT: checks failed on #696"),
            mid_turn(696_206, "no, use the other branch"),
        ])
        .await?;
    assert_eq!(
        staged,
        turns(&[
            (696_201, "launcher"),
            (696_202, "operator"),
            (696_203, "launcher"),
            (696_204, "machine"),
            (696_205, "launcher"),
            (696_206, "operator"),
        ])
    );
    db.cleanup().await
}

#[tokio::test]
async fn launcher_turn_for_a_spawned_session_needs_a_brief() -> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;

    let briefed = Session::new(&handle, TYPED_INTO);
    briefed.launched_by_spawn(true).await?;
    let opened = briefed
        .opened_by(&[
            first(696_301, "Read the failing test and fix it"),
            later(696_302, "good, now push it"),
        ])
        .await?;
    assert_eq!(
        opened,
        turns(&[(696_301, "launcher"), (696_302, "operator")])
    );

    let bare = Session::new(&handle, TYPED_INTO);
    bare.launched_by_spawn(false).await?;
    let opened = bare
        .opened_by(&[first(696_401, "look at the logs with me")])
        .await?;
    assert_eq!(opened, turns(&[(696_401, "operator")]));

    let resumed_later = Session::new(&handle, TYPED_INTO);
    resumed_later.launched_by_spawn(true).await?;
    sqlx::query(
        "UPDATE launch.launches SET created_at = now() + interval '1 day' WHERE session_uuid = $1",
    )
    .bind(resumed_later.uuid)
    .execute(&handle.pool)
    .await?;
    let opened = resumed_later
        .opened_by(&[first(696_601, "look at the logs with me")])
        .await?;
    assert_eq!(
        opened,
        turns(&[(696_601, "operator")]),
        "the launch came after the prompt"
    );

    let own = Session::new(&handle, TYPED_INTO);
    let opened = own
        .opened_by(&[first(696_501, "look at the logs with me")])
        .await?;
    assert_eq!(opened, turns(&[(696_501, "operator")]));
    db.cleanup().await
}

#[tokio::test]
async fn every_prompt_of_a_job_is_the_programs_until_a_person_resumes_the_session()
-> anyhow::Result<()> {
    let Some(db) = test_support::acquire_ephemeral_db().await? else {
        return Ok(());
    };
    let handle = db.persist().await?;
    for (launcher, first_id) in [("mike_job", 1_088_100), ("nightly-script", 1_088_200)] {
        let job = Session::new(&handle, TYPED_INTO).launched_by(launcher);
        let by_the_job = job
            .opened_by(&[
                first(first_id, "Which folder is this?"),
                later(first_id + 1, "How many files does it hold?"),
                later(first_id + 2, "stop it"),
                mid_turn(first_id + 3, "no, use the other branch"),
            ])
            .await?;
        let launched = |nth: u64| (first_id.cast_signed() + nth.cast_signed(), "launcher");
        assert_eq!(by_the_job, turns(&[0, 1, 2, 3].map(launched)), "{launcher}");

        let resumed = Session {
            origin: None,
            ..job
        };
        let after = resumed
            .opened_by(&[later(first_id + 4, "why did it stop?")])
            .await?;
        assert_eq!(
            after.last(),
            Some(&(first_id.cast_signed() + 4, "operator".to_owned()))
        );
    }
    db.cleanup().await
}
