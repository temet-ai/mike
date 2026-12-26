use std::sync::LazyLock;

use regex::Regex;

use super::hunks::words;

const SAME_QUESTION: f64 = 0.6;

static ONLY_THE_OPERATOR: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(concat!(
        r"(?i)\b(?:(?P<secret>credentials?|passwords?|passphrase|secrets?|api[ _-]?keys?|2fa|log ?in to|sign ?in to)",
        r"|(?P<money>pay(?:ing|ment)?s?|invoice|billing|budget|spend(?:ing)?|buy|subscription)",
        r"|(?P<access>(?:grant|give|need|needs|needing|request|without) (?:\w+ ){0,3}(?:access|permissions?))",
        r"|(?P<outside>(?:deploy|publish|release|push|send|post)(?:ed|ing|es)? (?:\w+ ){0,3}(?:to )?(?:production|prod|live|main|public|customers?|clients?)|force[- ]push)",
        r"|(?P<destroy>(?:delete|drop|wipe|erase|truncate)(?:s|d|ing)? (?:\w+ ){0,3}(?:database|table|data|branch|repo(?:sitory)?|history|backups?))",
        r"|(?P<law>legal|licen[cs]e terms|contract with))\b",
    ))
    .ok()
});

const KINDS: [&str; 6] = ["secret", "money", "access", "outside", "destroy", "law"];

pub fn only_the_operator(title: &str, body: &str) -> Option<&'static str> {
    let text = format!("{title}\n{body}");
    let found = ONLY_THE_OPERATOR.as_ref()?.captures(&text)?;
    KINDS.into_iter().find(|kind| found.name(kind).is_some())
}

pub fn asked_before(earlier: &str, now: &str) -> bool {
    let (earlier, now) = (words(earlier), words(now));
    let fewer = earlier.len().min(now.len());
    fewer > 0 && earlier.intersection(&now).count() as f64 / fewer as f64 >= SAME_QUESTION
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_only_the_operator_can_give_is_never_routed_away() {
        for body in [
            "I need the passphrase of the sandbox merchant",
            "Should I buy the larger plan?",
            "I need write access to the registry",
            "May I force-push the release branch?",
            "Deploy this to production now?",
            "Can I drop the old events table?",
        ] {
            assert!(only_the_operator("a question", body).is_some(), "{body}");
        }
    }

    #[test]
    fn the_fleets_own_matters_are_left_to_the_model() {
        for body in [
            "T1 and T2 both list src/parser/",
            "Take C4 off the framework task so that it can pass?",
            "The check reads the tokens file; which task exports it?",
        ] {
            assert_eq!(only_the_operator("a question", body), None, "{body}");
        }
    }

    #[test]
    fn a_question_put_again_in_other_words_is_the_same_question() {
        let first = "Which seat owns the parser folder?";
        assert!(asked_before(
            first,
            "Still open: which seat owns the parser folder now"
        ));
        assert!(!asked_before(first, "Which colour should the banner have?"));
        assert!(!asked_before("", ""));
    }
}
