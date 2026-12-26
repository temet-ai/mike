use super::*;

fn entry(id: i64, decision: Decision) -> LessonEntry {
    LessonEntry {
        id,
        revision: 12,
        version: 0,
        decision,
        counts: [1_234, 1_100, 100, 30, 4].into(),
        evidence: vec![],
        replacement: None,
        joined_with: None,
        note: None,
        prompt_only: false,
    }
    .supported_by(&[12_345_678; 9])
}

fn findings(count: usize) -> Vec<Finding> {
    (0..count)
        .map(|n| Finding::new(&format!("{n} {}", "\"p\" ".repeat(80)), &"\\d ".repeat(200)))
        .collect()
}

#[test]
fn every_new_decision_fits_beside_ten_findings_of_the_greatest_size() {
    let first = Assessment::default().next(Change {
        lessons: (0..30)
            .map(|n| entry(1_000_000 + n, Decision::Watch))
            .collect(),
        findings: findings(10)
            .iter()
            .map(|f| f.from_project(&"project ".repeat(20)))
            .collect(),
        questions: (0..10).map(|n| 1_000_000 + n).collect(),
        request_sha: "f".repeat(64),
        ..Change::default()
    });
    assert_eq!((first.lessons.len(), first.findings.len()), (MAX_NEW, 10));
    assert!(first.chars() <= MAX_CHARS, "{}", first.chars());
    assert!(chars(&first.render()) <= MAX_CHARS);
}

#[test]
fn the_oldest_decisions_leave_first_and_a_new_decision_replaces_the_old_one() {
    let mut assessment = Assessment::default();
    for review in 0..40_i64 {
        assessment = assessment.next(Change {
            lessons: vec![entry(review, Decision::Keep), entry(1_000, Decision::Watch)],
            standing: assessment.findings.iter().map(|f| f.id).collect(),
            findings: findings(1),
            files: (0..9)
                .map(|n| FileRef {
                    path: format!(".claude/rules/{n}.md"),
                    hash: "0123456789ab".to_owned(),
                })
                .collect(),
            request_sha: "f".repeat(64),
            ..Change::default()
        });
        assert!(assessment.chars() <= MAX_CHARS);
        assert!(assessment.lessons.len() <= MAX_LESSONS);
    }
    let kept: Vec<i64> = assessment.lessons.iter().map(|e| e.id).collect();
    assert!(!kept.contains(&0) && kept.contains(&39));
    assert_eq!(kept.iter().filter(|id| **id == 1_000).count(), 1);
    let recorded: Vec<i32> = assessment.findings.iter().map(|f| f.version).collect();
    assert_eq!(recorded, (31..=40).collect::<Vec<_>>());
}

#[test]
fn a_finding_that_is_not_named_again_is_left_out_and_its_id_is_not_reused() {
    let first = Assessment::default().next(Change {
        findings: findings(3),
        ..Change::default()
    });
    let second = first.next(Change {
        standing: vec![2],
        findings: vec![findings(1)[0].from_project("docs")],
        ..Change::default()
    });
    let ids: Vec<i64> = second.findings.iter().map(|f| f.id).collect();
    assert_eq!(ids, [2, 4]);
    assert_eq!(second.findings[0], first.findings[1]);
    assert!(!second.findings[1].first_recorded_in(2));
}

#[test]
fn the_position_never_moves_back() {
    let at = |item_id| Key {
        judged_at: DateTime::UNIX_EPOCH,
        item_id,
    };
    let ahead = Assessment::default().next(Change {
        position: Some(at(7)),
        ..Change::default()
    });
    let next = ahead.next(Change {
        position: Some(at(3)),
        ..Change::default()
    });
    assert_eq!(next.position, Some(at(7)));
}
