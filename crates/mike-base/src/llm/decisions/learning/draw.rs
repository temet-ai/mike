use sha2::{Digest, Sha256};

use super::case::Case;

const TEST_CASES: usize = 300;
const CALIBRATION_CASES: usize = 100;

fn lot(case: &Case) -> [u8; 32] {
    Sha256::digest(format!("replay:{}", case.id)).into()
}

fn drawn(cases: &[&Case], most: usize) -> Vec<i64> {
    let mut by_lot: Vec<&&Case> = cases.iter().collect();
    by_lot.sort_by_key(|case| lot(case));
    let answered = by_lot.iter().take(most);
    answered
        .filter(|case| case.incumbent.is_none())
        .map(|case| case.id)
        .collect()
}

pub fn wanted(test: &[&Case], calibration: &[&Case]) -> Vec<i64> {
    let mut wanted = drawn(test, TEST_CASES);
    wanted.extend(drawn(calibration, CALIBRATION_CASES));
    wanted
}
