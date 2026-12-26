use crate::store::persistence::lessons::proposals::ProposalSource;

pub fn lesson(id: i64, revision: i32) -> String {
    format!("lesson:{id}/rev:{revision}")
}

pub fn pair(newer: i64, older: i64) -> String {
    format!("pair:{newer}/{older}")
}

pub fn topics(project: i64, one: &str, other: &str) -> String {
    let (first, second) = if one <= other {
        (one, other)
    } else {
        (other, one)
    };
    format!("topics:{project}/{first}|{second}")
}

pub fn recall(project: i64, typed: &str) -> String {
    format!("recall:{project}/{typed}")
}

pub fn proposal(source: &ProposalSource) -> String {
    if let Some(id) = source.interjection_id() {
        format!("proposal:interjection:{id}")
    } else if let Some(id) = source.finish_check_turn_id() {
        format!("proposal:finish_check:{id}")
    } else {
        format!(
            "proposal:verdict:{}",
            source.verdict_id().unwrap_or_default()
        )
    }
}

pub fn neighbour(proposal: &str, lesson: i64) -> String {
    format!("{proposal}/lesson:{lesson}")
}

pub fn review(kind: &str, id: i64) -> String {
    format!("review:{kind}:{id}")
}

pub fn family(lesson: i64) -> String {
    format!("lesson_family:{lesson}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn topics_key_is_the_same_from_either_side() {
        assert_eq!(
            topics(3, "deploys", "deploying"),
            topics(3, "deploying", "deploys")
        );
        assert_ne!(topics(3, "a", "b"), topics(4, "a", "b"));
    }

    #[test]
    fn a_new_revision_of_a_lesson_is_another_case() {
        assert_ne!(lesson(7, 1), lesson(7, 2));
    }
}
