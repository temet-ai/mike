use std::sync::LazyLock;

use regex::Regex;

use super::compose::Decision;
use crate::point_evidence::place::place_of;
use crate::point_evidence::wording;

static SAID: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:you were (?:(?:clearly|explicitly|already) )?(?:told|asked|supposed|meant)|(?:i|we)\s+(?P<how>(?:(?:did|do|have|had|already|just|clearly|explicitly|never|not|didn['\u{2019}]?t|also)\s+)*)(?:say|said|tell|told|ask|asked))\b(?P<what>[^.!?;\n]{0,80})",
    )
    .ok()
});
static ACTION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?P<ban>(?:not to|to not|don['\u{2019}]?t|do not|never(?: to)?)\s+)?(?P<action>commit|push|merge|deploy|open (?:a |the )?(?:pr|pull request))\b")
        .ok()
});
static OTHER_NEGATION: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(not|never|don['\u{2019}]?t|why|what|how|whether|if)\b").ok()
});

static ASKS_IT: LazyLock<Option<Regex>> = LazyLock::new(|| {
    Regex::new(
        r"(?i)\b(?:did|do|have|had|when|where|if|why|what|whatever|whenever|unless|until|once)\s+$",
    )
    .ok()
});

fn class_of(action: &str) -> &'static str {
    match action.to_ascii_lowercase().as_str() {
        "commit" => "commit",
        "push" => "push",
        "merge" => "merge",
        "deploy" => "deploy",
        _ => "pr",
    }
}

fn denies(how: &str) -> bool {
    let how = how.to_ascii_lowercase();
    how.contains("never") || how.contains("not") || how.contains("didn")
}

pub fn restated(text: &str) -> Vec<(&'static str, Decision)> {
    let (Some(said), Some(action)) = (SAID.as_ref(), ACTION.as_ref()) else {
        return Vec::new();
    };
    let mut found: Vec<(&'static str, Decision)> = Vec::new();
    for sentence in said.captures_iter(text) {
        let what = sentence.name("what").map_or("", |m| m.as_str());
        let Some(place) = sentence.get(0).map(|m| m.start()..m.start() + 1) else {
            continue;
        };
        let is_asked = ASKS_IT
            .as_ref()
            .is_some_and(|re| re.is_match(&text[..place.start]));
        if is_asked
            || wording::is_conditional(what)
            || !place_of(text, &place).is_the_authors_own_words()
        {
            continue;
        }
        let denied = denies(sentence.name("how").map_or("", |m| m.as_str()));
        let mut read_to = 0;
        for hit in action.captures_iter(what) {
            let (Some(whole), Some(verb)) = (hit.get(0), hit.name("action")) else {
                continue;
            };
            let between = &what[read_to..whole.start()];
            if OTHER_NEGATION
                .as_ref()
                .is_some_and(|re| re.is_match(between))
            {
                break;
            }
            read_to = whole.end();
            let decision = match (denied, hit.name("ban").is_some()) {
                (true, _) => Decision::Neither,
                (false, true) => Decision::Forbids,
                (false, false) => Decision::Authorises,
            };
            let class = class_of(verb.as_str());
            if !found.iter().any(|(known, _)| *known == class) {
                found.push((class, decision));
            }
        }
    }
    found
}

#[cfg(test)]
mod tests {
    use super::super::compose::Decision::{Authorises, Forbids, Neither};
    use super::restated;

    #[test]
    fn restated_reads_what_the_operator_says_they_meant() {
        for (text, expected) in [
            (
                "i did say merge the code into main did i not?",
                vec![("merge", Authorises)],
            ),
            (
                "i did say commit push and deploy and release",
                vec![
                    ("commit", Authorises),
                    ("push", Authorises),
                    ("deploy", Authorises),
                ],
            ),
            ("I told you not to push", vec![("push", Forbids)]),
            ("I never said push it", vec![("push", Neither)]),
            ("we asked you to open a PR", vec![("pr", Authorises)]),
            ("you were supposed to merge it", vec![("merge", Authorises)]),
            ("you were told not to push", vec![("push", Forbids)]),
        ] {
            assert_eq!(restated(text), expected, "{text}");
        }
    }

    #[test]
    fn restated_leaves_open_what_the_words_do_not_settle() {
        for text in [
            "i did tell you to not wait on me, you can create the commits and merge it",
            "I asked you why you push so often",
            "you said you would push",
            "push it",
            "I said merge after the checks",
            "I told you to push only when I ask",
            "did I say push?",
            "you were not supposed to push",
            "> I told you to push",
            "he wrote \"I told you to push\" there",
        ] {
            assert!(restated(text).is_empty(), "{text}: {:?}", restated(text));
        }
    }
}
