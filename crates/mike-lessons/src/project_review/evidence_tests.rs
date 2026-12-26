use super::*;
use crate::project_review::assessment::Counts;
use crate::project_review::lesson::{Author, Replaced};
use crate::project_review::test_support::{dispute, generated, verdict};

fn lesson(id: i64, judged: i64) -> Lesson {
    generated(id, Counts::from([judged, 0, 0, 0, judged]))
}

#[test]
fn a_batch_is_cut_where_the_room_ends_and_one_verdict_always_fits() {
    let mut first = lesson(1, 30);
    first.text = "t".repeat(5_000);
    first.replaces = Some(Replaced {
        id: 9,
        text: "o".repeat(5_000),
        counts: None,
    });
    let mut big = verdict(1, 1, "used");
    big.rationale = "r".repeat(900);
    big.waiting = 400;
    let mut material = Material {
        verdicts: vec![big],
        lessons: HashMap::from([(1, first), (2, lesson(2, 9))]),
        repeats: Vec::new(),
    };
    material
        .verdicts
        .extend((2..=301).map(|id| verdict(id, 2, "ignored")));
    let one = material.batch(5_000);
    assert!(chars(&one.text) <= 5_000);
    assert!(one.verdicts >= 1 && one.cut);
    let all = material.batch(50_000);
    assert_eq!((all.verdicts, all.cut), (MAX_VERDICTS, true));
    assert_eq!(all.open.len(), 2);
    assert_eq!(material.key_after(&all).map(|key| key.item_id), Some(300));
}

#[test]
fn a_verdict_that_was_judged_again_is_marked_and_the_telling_rationales_are_shown() {
    let mut again = verdict(5, 1, "came_back");
    again.revised = true;
    let material = Material {
        verdicts: (1..=4)
            .map(|id| verdict(id, 1, "not_applicable"))
            .chain([again])
            .collect(),
        lessons: HashMap::from([(1, lesson(1, 5))]),
        repeats: Vec::new(),
    };
    let text = material.batch(5_000).text;
    assert!(text.contains("came_back 5; not_applicable 1 2 3 4; judged again 5"));
    assert!(text.contains("- 5 came_back: why 5") && !text.contains("why 1"));
    assert!(!text.contains("Quote:"));
}

#[test]
fn a_use_is_shown_beside_the_quotes_of_the_sessions_that_were_corrected_on_it() {
    let mut on_another_text = verdict(9, 1, "ignored");
    on_another_text.of_current_text = false;
    let mut disputed = lesson(1, 12);
    disputed.disputed = 3;
    let material = Material {
        verdicts: (1..=3)
            .map(|id| dispute(id, 1))
            .chain((4..=8).map(|id| verdict(id, 1, "used")))
            .chain([on_another_text])
            .collect(),
        lessons: HashMap::from([(1, disputed)]),
        repeats: Vec::new(),
    };
    let batch = material.batch(5_000);
    let text = &batch.text;
    assert!(
        text.contains("followed and then corrected on it 3; may be reworded; may be withdrawn")
    );
    assert!(text.contains("came_back 1 2 3; used 4 5 6 7 8; ignored 9; on an earlier text 9"));
    let shown = |line: &str| text.lines().filter(|l| l.contains(line)).count();
    assert_eq!((shown("Quote: words"), shown(" used: why 8")), (2, 1));
    let newest = material.newest_dispute(&batch, 1).map(|v| v.item_id);
    assert_eq!(newest, Some(3));
}

#[test]
fn files_that_changed_come_first_and_the_list_keeps_its_room() {
    let file = |n: usize, hash: &str| InstructionFile {
        path: format!(".claude/rules/{n:02}-{}.md", "long".repeat(8)),
        hash: hash.to_owned(),
        places: "3 locations".to_owned(),
    };
    let (_, before) = files_section(&[file(9, "aaaaaaaaaaaa")], &[]);
    let files: Vec<InstructionFile> = (0..40)
        .map(|n| {
            file(
                n,
                if n == 9 {
                    "bbbbbbbbbbbb"
                } else {
                    "cccccccccccc"
                },
            )
        })
        .collect();
    let (text, kept) = files_section(&files, &before);
    assert!(
        text.lines()
            .next()
            .is_some_and(|l| l.contains("09-") && l.ends_with(" changed"))
    );
    assert_eq!(text.matches("changed").count(), 1);
    assert!(chars(&text) <= FILES_ROOM && kept.len() == text.lines().count());
}

#[test]
fn the_instructions_every_session_reads_are_listed_before_agent_files() {
    let files =
        [".claude/agents/a.md", ".claude/rules/b.md", "AGENTS.md"].map(|path| InstructionFile {
            path: path.to_owned(),
            hash: "aaaaaaaaaaaa".to_owned(),
            places: "here".to_owned(),
        });
    let (_, kept) = files_section(&files, &[]);
    let paths: Vec<&str> = kept.iter().map(|file| file.path.as_str()).collect();
    assert_eq!(
        paths,
        ["AGENTS.md", ".claude/rules/b.md", ".claude/agents/a.md"]
    );
}

#[test]
fn a_known_repeat_is_shown_with_its_text_and_whether_it_may_be_joined() {
    let mut material = Material {
        verdicts: vec![verdict(1, 1, "ignored")],
        lessons: HashMap::from([(1, lesson(1, 5)), (2, lesson(2, 4))]),
        repeats: vec![(1, 2)],
    };
    let line = "States the same rule as L2 (used in 0 of 4 sessions; may be joined): Text of 2.";
    assert!(material.batch(5_000).text.contains(line));
    if let Some(other) = material.lessons.get_mut(&2) {
        other.author = Author::Person;
    }
    let text = material.batch(5_000).text;
    assert!(
        text.contains("may not be joined: L2: the operator wrote it"),
        "{text}"
    );
    if let Some(other) = material.lessons.get_mut(&2) {
        other.active = false;
    }
    assert!(!material.batch(5_000).text.contains("States the same rule"));
}
