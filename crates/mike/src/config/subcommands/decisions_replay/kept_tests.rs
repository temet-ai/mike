use std::collections::BTreeMap;
use std::os::unix::fs::PermissionsExt as _;

use super::*;
use crate::llm::decisions::point::noul;

fn request() -> DecisionRequest {
    DecisionRequest {
        model: "small-1".to_owned(),
        state: json!({"said": "my secret plan"}),
        questions: BTreeMap::from([(
            "agrees".to_owned(),
            noul("Does he like the secret plan?", "yes", "no"),
        )]),
    }
}

#[test]
fn only_with_text_does_a_request_keep_its_words() {
    let (digest, text) = (
        Keeps::Digest.request(&request()),
        Keeps::Text.request(&request()),
    );
    assert!(!digest.to_string().contains("secret"));
    assert_eq!(digest["questions"], json!({"agrees": {"type": "noul"}}));
    assert_eq!(text["state"]["said"], "my secret plan");
    assert_eq!(digest["digest"], text["digest"]);
}

#[test]
fn text_is_not_written_into_a_repository() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    let inside = folder.path().join("repo/deep");
    std::fs::create_dir_all(&inside)?;
    std::fs::create_dir(folder.path().join("repo/.git"))?;
    let out = inside.join("out.jsonl");
    assert!(Output::at(&out, true).is_err());
    assert!(Output::at(&out, false).is_ok());
    let outside = Output::at(&folder.path().join("out.jsonl"), true)?;
    assert_eq!(outside.keeps, Keeps::Text);
    assert!(Output::at(&folder.path().join("missing/out.jsonl"), false).is_err());
    Ok(())
}

#[test]
fn the_file_is_the_users_alone_and_a_link_is_replaced_not_followed() -> anyhow::Result<()> {
    let folder = tempfile::tempdir()?;
    let (target, out) = (folder.path().join("target"), folder.path().join("out"));
    std::fs::write(&target, "untouched")?;
    std::os::unix::fs::symlink(&target, &out)?;
    Output::at(&out, false)?.write([&json!({"a": 1}), &json!({"b": 2})])?;
    assert_eq!(std::fs::read_to_string(&target)?, "untouched");
    assert_eq!(std::fs::read_to_string(&out)?, "{\"a\":1}\n{\"b\":2}\n");
    let mode = std::fs::symlink_metadata(&out)?.permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    Ok(())
}
