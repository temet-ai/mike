use serde_json::json;

use super::unknown_topic::closeness_of;
use crate::lesson_evidence::asking::Features;
use crate::lesson_evidence::text::{content_words, share};
use crate::lesson_proposer::topics::normalise_topic;

const LEAST_LETTERS: usize = 3;
const PLACEHOLDERS: [&str; 5] = ["none", "topic", "name", "null", "xxx"];

pub fn is_a_topic_name(typed: &str) -> bool {
    let plain = typed.trim().to_lowercase();
    plain.chars().filter(|c| c.is_alphabetic()).count() >= LEAST_LETTERS
        && !plain.contains(['`', '<', '>', '…'])
        && !PLACEHOLDERS.contains(&plain.as_str())
}

pub fn alias_of(typed: &str, catalog: &[String], renamed: &[(String, String)]) -> Option<String> {
    let name = normalise_topic(typed)?;
    let same: Vec<&String> = catalog
        .iter()
        .filter(|topic| normalise_topic(topic).as_ref() == Some(&name))
        .collect();
    if let [only] = same.as_slice() {
        return Some((*only).clone());
    }
    if !same.is_empty() {
        return None;
    }
    renamed
        .iter()
        .find(|(old, _)| normalise_topic(old).as_ref() == Some(&name))
        .map(|(_, new)| new.clone())
        .filter(|new| catalog.contains(new))
}

pub fn closest_first(catalog: &[String], missing: &[String], most: usize) -> Vec<String> {
    let mut ranked: Vec<(f64, &String)> = catalog
        .iter()
        .map(|topic| {
            let closest = missing
                .iter()
                .map(|typed| closeness_of(typed, topic))
                .fold(0.0, f64::max);
            (closest, topic)
        })
        .collect();
    ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.cmp(b.1)));
    ranked
        .into_iter()
        .take(most)
        .map(|(_, topic)| topic.clone())
        .collect()
}

pub fn features(typed: &str, catalog: &[String], context: &str, none_key: &str) -> Features {
    let said = content_words(context);
    let mut found = Features::new();
    let mut closest = 0.0_f64;
    for topic in catalog.iter().filter(|topic| !topic.contains('/')) {
        let closeness = closeness_of(typed, topic);
        closest = closest.max(closeness);
        let name = content_words(topic);
        let named = share(name.intersection(&said).count(), name.len());
        found.insert(format!("opt/{topic}/closeness"), json!(closeness));
        found.insert(format!("opt/{topic}/named_before"), json!(named));
        found.insert(format!("opt/{topic}/is_none"), json!(0.0));
    }
    found.insert(format!("opt/{none_key}/is_none"), json!(1.0));
    found.insert(format!("opt/{none_key}/closest"), json!(closest));
    found
}

#[cfg(test)]
mod tests {
    use super::*;

    fn topics(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn placeholders_from_an_example_are_no_topic_names() {
        for typed in ["X", "…", "none", "` and suffix `", "12"] {
            assert!(!is_a_topic_name(typed), "{typed}");
        }
        assert!(is_a_topic_name("ci runs"));
        assert!(is_a_topic_name("garage-electronics"));
    }

    #[test]
    fn alias_of_takes_the_one_topic_with_the_same_name_or_the_one_it_became() {
        let catalog = topics(&["temet-work daemon", "deploys"]);
        assert_eq!(
            alias_of("Temet-Work-Daemon", &catalog, &[]).as_deref(),
            Some("temet-work daemon")
        );
        let renamed = [("deploy-steps".to_owned(), "deploys".to_owned())];
        assert_eq!(
            alias_of("deploy steps", &catalog, &renamed).as_deref(),
            Some("deploys")
        );
        let gone = [("deploy-steps".to_owned(), "releases".to_owned())];
        assert_eq!(alias_of("deploy steps", &catalog, &gone), None);
        let twice = topics(&["proxy deploys", "proxy-deploys"]);
        assert_eq!(alias_of("proxy_deploys", &twice, &[]), None);
    }

    #[test]
    fn closest_first_keeps_a_near_name_that_is_late_in_the_alphabet() {
        let mut catalog: Vec<String> = (0..80).map(|n| format!("area-{n:02}")).collect();
        catalog.push("worktree-cleanup".to_owned());
        let offered = closest_first(&catalog, &topics(&["worktree cleaning"]), 60);
        assert_eq!(offered.len(), 60);
        assert_eq!(offered[0], "worktree-cleanup");
    }

    #[test]
    fn features_rank_the_options_by_name_and_by_what_was_said() {
        let catalog = topics(&["deploy-safety", "docs/pages"]);
        let found = features("deploy-safeties", &catalog, "safety of a deploy", "none");
        assert_eq!(found["opt/deploy-safety/named_before"], json!(1.0));
        assert_eq!(found["opt/none/is_none"], json!(1.0));
        assert!(!found.keys().any(|name| name.contains("docs")));
    }
}
