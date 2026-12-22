use std::collections::BTreeMap;

use serde_json::{Value, json};

use super::threshold::Bin;
use crate::features_settings::cross_session::CrossSessionSettings;

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Tally {
    pub k: f64,
    pub n: f64,
}

pub type SourceCounts = BTreeMap<String, Tally>;

#[derive(Debug, Clone, PartialEq)]
pub struct BinInput {
    pub lower_edge: f64,
    pub sources: SourceCounts,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Weighted {
    pub bins: Vec<Bin>,
    pub totals: SourceCounts,
    pub n_raw: i64,
    pub n_weighted: f64,
}

pub fn bin_edge(value: Option<&str>) -> Option<f64> {
    match value? {
        "[0,0.5)" => Some(0.0),
        v => v.parse().ok(),
    }
}

pub fn weigh(inputs: &[BinInput], settings: &CrossSessionSettings) -> Weighted {
    let mut totals = SourceCounts::new();
    let mut bins = Vec::with_capacity(inputs.len());
    for input in inputs {
        let (mut k, mut n) = (0.0, 0.0);
        for (source, tally) in &input.sources {
            let weight = settings.source_weight(source);
            k += weight * tally.k;
            n += weight * tally.n;
            let total = totals.entry(source.clone()).or_default();
            total.k += tally.k;
            total.n += tally.n;
        }
        if n > 0.0 {
            bins.push(Bin {
                lower_edge: input.lower_edge,
                k,
                n,
            });
        }
    }
    let n_raw = totals.values().map(|t| t.n).sum::<f64>().round() as i64;
    let n_weighted = bins.iter().map(|b| b.n).sum();
    Weighted {
        bins,
        totals,
        n_raw,
        n_weighted,
    }
}

pub fn by_source_json(totals: &SourceCounts, settings: &CrossSessionSettings) -> Value {
    Value::Object(
        totals
            .iter()
            .map(|(source, t)| {
                (
                    source.clone(),
                    json!({"k": t.k, "n": t.n, "weight": settings.source_weight(source)}),
                )
            })
            .collect(),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(edge: f64, sources: &[(&str, f64, f64)]) -> BinInput {
        BinInput {
            lower_edge: edge,
            sources: sources
                .iter()
                .map(|(s, k, n)| ((*s).to_owned(), Tally { k: *k, n: *n }))
                .collect(),
        }
    }

    #[test]
    fn weigh_scales_each_source_by_its_weight_and_keeps_raw_totals() {
        let settings = CrossSessionSettings {
            weight_session_reply: 0.5,
            ..CrossSessionSettings::default()
        };
        let w = weigh(
            &[
                input(0.9, &[("operator", 2.0, 2.0), ("session_reply", 4.0, 8.0)]),
                input(0.8, &[("session_reply", 3.0, 4.0)]),
            ],
            &settings,
        );
        assert_eq!(w.n_raw, 14);
        assert!((w.bins[0].n - 6.0).abs() < 1e-9);
        assert!((w.bins[0].k - 4.0).abs() < 1e-9);
        assert!((w.bins[1].n - 2.0).abs() < 1e-9);
        assert!((w.n_weighted - 8.0).abs() < 1e-9);
        assert_eq!(w.totals["session_reply"].n, 12.0);
    }

    #[test]
    fn weigh_drops_a_bin_whose_every_source_has_weight_zero() {
        let settings = CrossSessionSettings {
            weight_session_reply: 0.0,
            ..CrossSessionSettings::default()
        };
        let w = weigh(&[input(0.9, &[("session_reply", 4.0, 8.0)])], &settings);
        assert!(w.bins.is_empty());
        assert_eq!(w.n_raw, 8);
    }

    #[test]
    fn bin_edge_reads_the_low_bucket_and_decimal_edges() {
        assert_eq!(bin_edge(Some("[0,0.5)")), Some(0.0));
        assert_eq!(bin_edge(Some("0.85")), Some(0.85));
        assert_eq!(bin_edge(Some("junk")), None);
        assert_eq!(bin_edge(None), None);
    }
}
