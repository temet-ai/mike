use serde_json::Value;

use super::selection_model::{Cut, KeepBar, Priors, SelectionModel};

const ROUNDING: f64 = 1e-9;

fn is_share(value: f64) -> bool {
    (-ROUNDING..=1.0 + ROUNDING).contains(&value)
}

fn has_shares_only(bar: &KeepBar) -> bool {
    let Ok(Value::Object(named)) = serde_json::to_value(bar) else {
        return false;
    };
    let mut shares = named.values().map(Value::as_f64);
    shares.all(|share| share.is_some_and(is_share))
}

fn fault_of_cut(cut: &Cut) -> Option<&'static str> {
    if cut.hold_below.is_some_and(|below| !is_share(below)) {
        return Some("it holds below something that is no share");
    }
    let keep = cut.keep.as_ref()?;
    if !is_share(keep.from) {
        return Some("it keeps from something that is no share");
    }
    (!has_shares_only(&keep.bar)).then_some("what it is measured against is no share")
}

fn has_usual_shares(priors: &Priors) -> bool {
    [priors.person, priors.program]
        .iter()
        .all(|rates| is_share(rates.applicable) && is_share(rates.used))
}

fn fault_of(model: &SelectionModel) -> Option<String> {
    if !model.reads_these_features() {
        return Some("it reads other inputs than this mike has, or a weight is missing".to_owned());
    }
    if !has_usual_shares(&model.priors) {
        return Some("a usual rate is no share".to_owned());
    }
    [("warm", &model.cuts.warm), ("cold", &model.cuts.cold)]
        .into_iter()
        .find_map(|(name, cut)| Some(format!("{} ({name})", fault_of_cut(cut)?)))
}

pub fn usable(stored: Value) -> Result<SelectionModel, String> {
    let model: SelectionModel =
        serde_json::from_value(stored).map_err(|_| "it cannot be read".to_owned())?;
    match fault_of(&model) {
        Some(fault) => Err(fault),
        None => Ok(model),
    }
}

#[cfg(test)]
#[path = "selection_check_tests.rs"]
mod tests;
