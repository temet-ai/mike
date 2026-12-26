use serde_json::{Value, json};

use super::usable;
use crate::lesson_cache::selection_model::{
    Cut, Cuts, INPUTS, Keep, KeepBar, Priors, SelectionModel,
};

fn stored() -> Value {
    let bar = KeepBar {
        applied: 0.4,
        beside_text: 1.0,
        ..KeepBar::default()
    };
    let cuts = Cuts {
        warm: Cut {
            hold_below: Some(0.3),
            keep: Some(Keep { from: 0.2, bar }),
        },
        cold: Cut::default(),
    };
    let model = SelectionModel::new(vec![0.1; INPUTS], None, Priors::EVEN, cuts);
    serde_json::to_value(model).unwrap_or_default()
}

#[test]
fn usable_takes_a_sound_model_also_when_it_keeps_from_below_where_it_holds() {
    let read = usable(stored()).map(|model| model.cuts.warm.hold_below);
    assert_eq!(read, Ok(Some(0.3)));
}

#[test]
fn usable_names_what_is_wrong_with_a_damaged_model() {
    let with = |place: &str, value: Value| {
        let mut damaged = stored();
        if let Some(field) = damaged.pointer_mut(place) {
            *field = value;
        }
        usable(damaged).err().unwrap_or_default()
    };
    for (place, value, says) in [
        ("/cuts/warm/hold_below", json!(7.0), "holds below"),
        ("/cuts/warm/hold_below", json!(-0.2), "holds below"),
        ("/cuts/warm/keep/from", json!(1.5), "keeps from"),
        (
            "/cuts/warm/keep/bar/applied",
            json!(40.0),
            "measured against",
        ),
        ("/cuts/warm", json!("oops"), "cannot be read"),
        ("/cuts/warm/keep/bar", json!(null), "cannot be read"),
        ("/applicable/3", json!(null), "cannot be read"),
        ("/applicable/3", json!("0.1"), "cannot be read"),
        ("/applicable", json!([0.1]), "a weight is missing"),
        ("/features/0", json!("two"), "other inputs"),
        ("/priors/program/used", json!(3.0), "usual rate"),
        ("/kind", json!("a guess"), "cannot be read"),
    ] {
        let why = with(place, value.clone());
        assert!(why.contains(says), "{place} = {value}: {why}");
    }
    assert!(usable(json!(null)).is_err());
}
