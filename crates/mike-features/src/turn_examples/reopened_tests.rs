use std::collections::HashMap;

use super::{Given, Sources, no_longer_given};
use crate::dossier::turn_receipts::effect::ShipKind;
use crate::dossier::turn_receipts::{Call, EXTRACTOR, GitEvent};
use crate::llm::decisions::learning::{ExampleKey, NewExample};
use crate::turn_examples::live::LiveAnswers;
use crate::turn_examples::natural::Natural;
use crate::turn_examples::outcomes::{DIRECT, Made, READ};
use crate::turn_examples::tests::{bash, turn};
use crate::turn_examples::{links, natural};

fn labels_from(made: Made) -> Vec<ExampleKey> {
    let turn = turn(&[bash("./ship.sh", "done")], "Pushed.", None);
    let mut natural = Natural::default();
    let made = HashMap::from([(turn.context.turn_id, made)]);
    natural.add(&turn, &LiveAnswers::default(), &made);
    natural.examples.iter().map(NewExample::key).collect()
}

fn proven_by_the_push() -> Made {
    let event = GitEvent {
        id: 4,
        kind: ShipKind::Push,
    };
    Made {
        calls: vec![Call {
            git_events: vec![event],
            ..bash("./ship.sh", "done")
        }],
        ..Made::default()
    }
}

fn only_likely() -> Made {
    Made {
        likely_moved_by: Some(71),
        ..Made::default()
    }
}

#[test]
fn a_label_whose_fact_reopened_is_no_longer_given() {
    let proven = labels_from(proven_by_the_push());
    assert_eq!(proven.len(), 1);
    let reopened: Given = labels_from(Made {
        calls: vec![bash("./ship.sh", "done")],
        ..Made::default()
    })
    .into_iter()
    .collect();
    assert_eq!(no_longer_given(proven.clone(), &reopened), proven);
    let still: Given = proven.iter().cloned().collect();
    assert!(no_longer_given(proven, &still).is_empty());
}

#[test]
fn a_direct_label_replaces_the_weaker_one_of_the_same_question() {
    let weaker = labels_from(only_likely());
    let direct = labels_from(proven_by_the_push());
    assert_eq!((weaker[0].source.as_str(), weaker.len()), (READ, 1));
    assert_eq!((direct[0].source.as_str(), direct.len()), (DIRECT, 1));
    let held = [weaker.clone(), direct.clone()].concat();
    let given: Given = direct.into_iter().collect();
    assert_eq!(no_longer_given(held, &given), weaker);
}

#[test]
fn every_source_that_reads_a_turn_is_checked_and_no_other() {
    let sources = Sources::of_a_turn();
    assert!(sources.names.contains(&EXTRACTOR));
    assert!(!sources.names.contains(&links::SOURCE));
    assert_eq!(sources.names.len(), natural::SOURCES.len());
    assert_eq!(sources.points.len(), sources.names.len());
    assert_eq!(sources.versions.len(), sources.names.len());
}
