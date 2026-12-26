use super::*;

fn lesson(id: i64, judged: i64, last: Option<(Decision, i64)>) -> Lesson {
    let counts = |judged| Counts {
        judged,
        not_applicable: judged,
        ..Counts::default()
    };
    Lesson {
        id,
        revision: 1,
        text: format!("Text of {id}."),
        source: "harvester".to_owned(),
        active: true,
        own: true,
        counts: counts(judged),
        rewordings: 0,
        in_rules_file: false,
        reach: "any".to_owned(),
        replaces: None,
        last: last.map(|(decision, then)| LessonEntry {
            id,
            revision: 1,
            version: 3,
            decision,
            counts: counts(then),
            evidence: Vec::new(),
            replacement: None,
            joined_with: None,
            note: None,
            prompt_only: false,
        }),
    }
}

fn verdict(item_id: i64, lesson_id: i64, label: &str) -> Verdict {
    Verdict {
        item_id,
        judged_at: DateTime::UNIX_EPOCH,
        lesson_id,
        label: label.to_owned(),
        rationale: format!("why {item_id}"),
        revised: false,
        waiting: 0,
    }
}

#[test]
fn a_kept_lesson_opens_again_when_something_new_is_known() {
    let quiet = verdict(1, 1, "ignored");
    let kept = |judged, then| lesson(1, judged, Some((Decision::Keep, then)));
    assert!(kept(11, 6).settled(&[&quiet]));
    assert!(!kept(12, 6).settled(&[&quiet]), "twice as many sessions");
    assert!(!kept(7, 6).settled(&[&verdict(2, 1, "came_back")]));
    assert!(!kept(7, 6).settled(&[&verdict(2, 1, "corrected_anyway")]));
    let mut edited = kept(7, 6);
    edited.revision = 2;
    assert!(!edited.settled(&[&quiet]));
    assert!(!lesson(1, 7, Some((Decision::Watch, 6))).settled(&[&quiet]));
    assert!(!lesson(1, 7, None).settled(&[&quiet]));
    let mut retired = lesson(1, 7, None);
    retired.active = false;
    assert!(retired.settled(&[&quiet]));
}

#[test]
fn the_rule_for_a_rewording_needs_ten_sessions_and_at_most_a_tenth_used() {
    let mut weak = lesson(1, 10, None);
    weak.counts.used = 1;
    assert_eq!(weak.may_be_reworded(), Ok(()));
    weak.counts.used = 2;
    assert!(weak.may_be_reworded().is_err());
    assert!(lesson(1, 9, None).may_be_reworded().is_err());
    for change in [
        (|l: &mut Lesson| l.own = false) as fn(&mut Lesson),
        |l| l.source = "operator".to_owned(),
        |l| l.rewordings = 2,
        |l| l.active = false,
        |l| l.in_rules_file = true,
    ] {
        let mut other = lesson(1, 30, None);
        change(&mut other);
        assert!(other.may_be_reworded().is_err());
    }
}

#[test]
fn a_batch_is_cut_where_the_room_ends_and_one_verdict_always_fits() {
    let mut first = lesson(1, 30, None);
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
        lessons: HashMap::from([(1, first), (2, lesson(2, 9, None))]),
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
        lessons: HashMap::from([(1, lesson(1, 5, None))]),
        repeats: Vec::new(),
    };
    let text = material.batch(5_000).text;
    assert!(text.contains("came_back 5; not_applicable 1 2 3 4; judged again 5"));
    assert!(text.contains("- 5 came_back: why 5") && !text.contains("why 1"));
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
fn rules_file_lesson_may_leave_the_file_after_any_number_of_rewordings() {
    let mut weak = lesson(1, 10, None);
    assert!(
        weak.may_leave_rules_file().is_err(),
        "it is not in the file"
    );
    weak.in_rules_file = true;
    weak.rewordings = 5;
    assert_eq!(weak.may_leave_rules_file(), Ok(()));
    weak.source = "operator".to_owned();
    assert!(weak.may_leave_rules_file().is_err());
}

#[test]
fn a_known_repeat_is_shown_with_its_text_and_whether_it_may_be_joined() {
    let mut material = Material {
        verdicts: vec![verdict(1, 1, "ignored")],
        lessons: HashMap::from([(1, lesson(1, 5, None)), (2, lesson(2, 4, None))]),
        repeats: vec![(1, 2)],
    };
    let line = "States the same rule as L2 (used in 0 of 4 sessions; may be joined): Text of 2.";
    assert!(material.batch(5_000).text.contains(line));
    if let Some(other) = material.lessons.get_mut(&2) {
        other.source = "operator".to_owned();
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
