use std::collections::HashMap;

use super::grade::is_read_as_shown;

#[test]
fn is_read_as_shown_for_a_work_thread_with_shown_text_is_true() {
    let shown = HashMap::from([
        ("work_thread:release", "the thread the search returned"),
        ("note:1", "a note"),
    ]);

    assert!(is_read_as_shown("work_thread:release", &shown));
    assert!(!is_read_as_shown("work_thread:other", &shown));
    assert!(!is_read_as_shown("note:1", &shown));
}
