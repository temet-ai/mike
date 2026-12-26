use super::super::test_data::{at, dice, supply};
use super::*;

const OLD: i64 = 1;
const NEW: i64 = 2;

fn said(n: i64) -> Said {
    let one_of = |salt| match (dice(n, salt) * 3.0) as i64 {
        0 => None,
        1 => Some(false),
        _ => Some(true),
    };
    Said {
        applied: one_of(1),
        used: one_of(2),
    }
}

fn counted_again(known: &[(Supply, Said)], lessons: &[i64]) -> UseRecord {
    let sessions = |has: fn(&Said) -> bool| {
        let found: BTreeSet<i64> = known
            .iter()
            .filter(|(supply, said)| lessons.contains(&supply.lesson_id) && has(said))
            .map(|(supply, _)| supply.session_id)
            .collect();
        i64::try_from(found.len()).unwrap_or(i64::MAX)
    };
    UseRecord {
        judged: sessions(|said| said.applied.is_some()),
        applicable: sessions(|said| said.applied == Some(true)),
        told: sessions(|said| said.used.is_some()),
        used: sessions(|said| said.used == Some(true)),
    }
}

#[test]
fn the_kept_counts_are_what_counting_the_whole_history_again_gives() {
    let rewrites = [Rewrite {
        newer: NEW,
        older: OLD,
        since: at(0),
    }];
    let mut ledger = Ledger::new(&rewrites);
    let mut known: Vec<(Supply, Said)> = Vec::new();
    for n in 0..300 {
        if n % 3 == 2 {
            let (gone, said) = known.swap_remove((dice(n, 3) * known.len() as f64) as usize);
            ledger.forget(&gone, said);
        } else {
            let lesson = if dice(n, 4) < 0.5 { OLD } else { NEW };
            let given = supply(n, lesson, (dice(n, 5) * 12.0) as i64, n);
            ledger.learn(&given, said(n));
            known.push((given, said(n)));
        }
        let record_of = |lesson| ledger.known_to(&supply(999, lesson, 77, 500)).0;
        assert_eq!(record_of(OLD), counted_again(&known, &[OLD]), "after {n}");
        assert_eq!(
            record_of(NEW),
            counted_again(&known, &[OLD, NEW]),
            "after {n}"
        );
    }
}
