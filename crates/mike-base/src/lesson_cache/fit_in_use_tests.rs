use std::time::Duration;

use chrono::Utc;

use super::*;
use crate::lesson_cache::selection_model::{Cuts, INPUTS, Priors, SelectionModel};

fn fit(fit_id: i64) -> ActiveSelection {
    ActiveSelection {
        fit_id,
        learnt_until: Utc::now(),
        model: SelectionModel::new(vec![0.0; INPUTS], None, Priors::EVEN, Cuts::default()),
    }
}

#[test]
fn a_fit_that_nothing_confirmed_for_half_an_hour_no_longer_decides() {
    let (used, start) = (FitInUse::default(), Instant::now());
    let decides = |minutes: u64| {
        let now = start + Duration::from_secs(60 * minutes);
        used.at(now).map(|fit| fit.fit_id)
    };
    assert_eq!(decides(0), None);
    used.confirm(Some(fit(7)), start);
    assert_eq!((decides(29), decides(30)), (Some(7), None));
    used.confirm(Some(fit(7)), start + Duration::from_secs(60 * 20));
    assert_eq!((decides(49), decides(50)), (Some(7), None));
    used.confirm(None, start + Duration::from_secs(60 * 20));
    assert_eq!(decides(21), None);
}
