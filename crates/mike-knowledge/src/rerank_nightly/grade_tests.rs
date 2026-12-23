use serde_json::json;

use super::grade::first_ten_candidates;
use crate::search_ranking::tuning::GradeCandidate;

fn candidate(reference: &str) -> GradeCandidate {
    GradeCandidate {
        reference: reference.to_owned(),
        kind: "note".to_owned(),
        lexical: 0.0,
        semantic: 0.5,
        rerank_score: Some(0.9),
    }
}

#[test]
fn first_ten_candidates_with_a_work_thread_the_search_showed_leave_it_to_the_shown_text() {
    let references = ["note:1", "work_thread:release", "work_thread:other"];
    let returned = json!([
        {"reference": "work_thread:release", "shown": "the thread the search returned"},
        {"reference": "note:1", "shown": "a note"},
        {"reference": "work_thread:other", "shown": " "}
    ]);

    let (candidates, documents) = first_ten_candidates(
        references.map(candidate).to_vec(),
        references.map(|r| format!("text of {r}")).to_vec(),
        &returned,
    );

    let kept: Vec<&str> = candidates.iter().map(|c| c.reference.as_str()).collect();
    assert_eq!(kept, ["note:1", "work_thread:other"]);
    assert_eq!(documents, ["text of note:1", "text of work_thread:other"]);
}
