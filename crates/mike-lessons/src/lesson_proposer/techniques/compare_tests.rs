use super::*;

fn lesson(lesson_id: i64, is_example: bool, withdrawn: bool) -> NearLesson {
    NearLesson {
        lesson_id,
        text: "text".to_owned(),
        is_example,
        withdrawn,
        distance: 0.2,
    }
}

fn file() -> GuidanceRow {
    GuidanceRow {
        reference: "file:testing.md".to_owned(),
        source_name: "rules".to_owned(),
        relative_path: "testing.md".to_owned(),
        title: "testing".to_owned(),
        body: "text".to_owned(),
        metadata: json!({}),
        similarity: None,
    }
}

fn standing(relation: Relation, lesson: &str, document: &str) -> Result<Standing, String> {
    let lessons = [
        self::lesson(10, true, false),
        self::lesson(20, false, false),
        self::lesson(30, true, true),
    ];
    let answer = Answer {
        relation,
        lesson: lesson.to_owned(),
        document: document.to_owned(),
        reason: String::new(),
    };
    let near = Near {
        lessons: &lessons,
        documents: &[file()],
    };
    settle(&answer, near)
}

#[test]
fn settle_backs_only_a_worked_example_that_is_in_use() {
    use Relation::SameMethod;
    assert_eq!(
        standing(SameMethod, "L1", ""),
        Ok(Standing::Backs { lesson_id: 10 })
    );
    assert_eq!(
        standing(SameMethod, "L2", ""),
        Ok(Standing::TurnedDown(Refusal::CoveredByLesson(20)))
    );
    assert_eq!(
        standing(SameMethod, "L3", ""),
        Ok(Standing::TurnedDown(Refusal::WithdrawnBefore(30)))
    );
}

#[test]
fn settle_keeps_a_disagreement_with_a_lesson_and_yields_to_a_file() {
    use Relation::Contradicts;
    assert_eq!(
        standing(Contradicts, "L2", ""),
        Ok(Standing::Disagrees {
            lesson_id: 20,
            distance: 0.2
        })
    );
    assert_eq!(standing(Contradicts, "L3", ""), Ok(Standing::New));
    assert_eq!(
        standing(Contradicts, "", "testing.md"),
        Ok(Standing::TurnedDown(Refusal::DisagreesWithFile(
            "testing.md".to_owned()
        )))
    );
}

#[test]
fn settle_refuses_an_answer_that_names_nothing_shown() {
    for mark in ["", "L0", "L4", "20"] {
        assert!(
            standing(Relation::AlreadyCovered, mark, "").is_err(),
            "{mark}"
        );
    }
    assert_eq!(standing(Relation::New, "L9", ""), Ok(Standing::New));
}

#[test]
fn render_marks_examples_apart_from_lessons() {
    let lessons = [lesson(10, true, false), lesson(20, false, false)];
    let near = Near {
        lessons: &lessons,
        documents: &[],
    };
    let shown = render("the new one", near).unwrap_or_default();
    assert!(shown.contains("L1 (worked example)"));
    assert!(shown.contains("L2 (lesson)"));
}

#[test]
fn comparison_scrubs_both_sources_and_abstains_on_private_keys() {
    let mut lessons = [lesson(10, true, false)];
    lessons[0].text = "address someone@host.example".to_owned();
    let mut documents = [file()];
    documents[0].body = "see /home/someone/work".to_owned();
    let show = |documents: &[GuidanceRow]| {
        render(
            "example",
            Near {
                lessons: &lessons,
                documents,
            },
        )
    };
    let shown = show(&documents).unwrap_or_default();
    assert!(shown.contains("~/work") && shown.contains("[removed]"));
    assert!(!shown.contains("someone"));
    documents[0].body = "-----BEGIN OPENSSH PRIVATE KEY-----".to_owned();
    assert!(show(&documents).is_none());
}
