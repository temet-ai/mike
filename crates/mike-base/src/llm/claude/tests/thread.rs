use super::*;
use crate::llm::claude::bin_env::BinEnv;
use crate::llm::openrouter::thread_call::Continued;
use crate::llm::{LlmRole, OpenRouterClient};

struct ThreadedClaude {
    _dir: tempfile::TempDir,
    _bin: BinEnv,
    log: PathBuf,
}

impl ThreadedClaude {
    fn install() -> anyhow::Result<Self> {
        let dir = tempfile::tempdir()?;
        let log = dir.path().join("calls");
        let saved = dir.path().join("saved");
        std::fs::create_dir(&saved)?;
        let body = format!(
            r#"input=$(cat)
from=
prev=
for arg in "$@"; do [ "$prev" = "--resume" ] && from=$arg; prev=$arg; done
printf '%s|%s|%s|%s\n' "$from" "$input" "$PWD" "$*" >> {log}
if [ "$from" = "broken" ]; then echo "the service is overloaded" >&2; exit 1; fi
if [ -n "$from" ] && [ ! -f "{saved}/$from" ]; then
  echo "No conversation found with session ID: $from" >&2; exit 1
fi
id="c$(ls {saved} | wc -l | tr -d ' ')"
touch "{saved}/$id"
printf '{{"type":"result","subtype":"success","is_error":false,"session_id":"%s","usage":{{"input_tokens":10,"cache_read_input_tokens":90,"output_tokens":5,"cache_creation":{{"ephemeral_1h_input_tokens":10}}}},"structured_output":{{"n":1}}}}' "$id""#,
            log = log.display(),
            saved = saved.display(),
        );
        let bin = fake_claude(dir.path(), &body)?;
        Ok(Self {
            _bin: BinEnv::point_at(&bin),
            _dir: dir,
            log,
        })
    }

    fn calls(&self) -> anyhow::Result<Vec<Vec<String>>> {
        Ok(std::fs::read_to_string(&self.log)?
            .lines()
            .map(|line| line.splitn(4, '|').map(str::to_owned).collect())
            .collect())
    }
}

fn writer() -> anyhow::Result<OpenRouterClient> {
    Ok(
        OpenRouterClient::new(String::new(), "claude/haiku".to_owned(), None, None)?
            .with_role(LlmRole::Steerer),
    )
}

fn continued<'a>(conversation: &'a str, message: &'a str) -> Option<Continued<'a>> {
    Some(Continued {
        conversation,
        message,
    })
}

#[tokio::test]
#[serial_test::serial(llm_provider)]
async fn a_continued_call_forks_from_the_accepted_conversation() -> anyhow::Result<()> {
    let claude = ThreadedClaude::install()?;
    let writer = writer()?;
    let schema = schema();
    let first = writer
        .verdict_in_thread::<Value>("judge", "everything", None, &schema)
        .await?;
    let kept = first
        .conversation
        .ok_or_else(|| anyhow::anyhow!("the first call was not kept"))?;
    assert_eq!((kept.id.as_str(), kept.forked_from), ("c0", None));
    assert_eq!((kept.tokens, kept.cached_secs), (105, 3_600));
    let next = writer
        .verdict_in_thread::<Value>(
            "judge",
            "everything again",
            continued("c0", "news"),
            &schema,
        )
        .await?;
    let forked = next
        .conversation
        .ok_or_else(|| anyhow::anyhow!("the second call was not kept"))?;
    assert_eq!(forked.forked_from.as_deref(), Some("c0"));
    assert_eq!(forked.id, "c1");
    let calls = claude.calls()?;
    assert_eq!(calls.len(), 2);
    assert_eq!(calls[0][..2], ["".to_owned(), "everything".to_owned()]);
    assert_eq!(calls[1][..2], ["c0".to_owned(), "news".to_owned()]);
    assert_eq!(calls[0][2], calls[1][2], "both run in one folder");
    assert!(calls[0][2].ends_with("claude-threads"), "{}", calls[0][2]);
    assert!(calls[1][3].contains("--resume c0 --fork-session"));
    assert!(
        calls
            .iter()
            .all(|c| !c[3].contains("--no-session-persistence"))
    );
    Ok(())
}

#[tokio::test]
#[serial_test::serial(llm_provider)]
async fn a_missing_conversation_is_answered_from_the_full_message() -> anyhow::Result<()> {
    let claude = ThreadedClaude::install()?;
    let schema = schema();
    let answer = writer()?
        .verdict_in_thread::<Value>("judge", "everything", continued("gone", "news"), &schema)
        .await?;
    let kept = answer
        .conversation
        .ok_or_else(|| anyhow::anyhow!("the answer was not kept"))?;
    assert_eq!(kept.forked_from, None);
    let calls = claude.calls()?;
    let said: Vec<(&str, &str)> = calls
        .iter()
        .map(|c| (c[0].as_str(), c[1].as_str()))
        .collect();
    assert_eq!(said, [("gone", "news"), ("", "everything")]);
    Ok(())
}

#[tokio::test]
#[serial_test::serial(llm_provider)]
async fn a_continued_call_that_fails_is_asked_again_from_the_full_message() -> anyhow::Result<()> {
    let claude = ThreadedClaude::install()?;
    let schema = schema();
    let answer = writer()?
        .verdict_in_thread::<Value>("judge", "everything", continued("broken", "news"), &schema)
        .await?;
    let kept = answer
        .conversation
        .ok_or_else(|| anyhow::anyhow!("the answer was not kept"))?;
    assert_eq!(kept.forked_from, None);
    let calls = claude.calls()?;
    let said: Vec<(&str, &str)> = calls
        .iter()
        .map(|c| (c[0].as_str(), c[1].as_str()))
        .collect();
    assert_eq!(said, [("broken", "news"), ("", "everything")]);
    Ok(())
}
