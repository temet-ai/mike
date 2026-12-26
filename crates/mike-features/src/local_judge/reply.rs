use serde_json::Value;

use crate::analysis::judge::jev::POINT;
use crate::api::decisions_moves::CORRECTED;
use crate::llm::decisions::local_answers::LocalAnswer;
use crate::llm::decisions::ours::routes::Corrections;

const YES_FROM: f64 = 0.5;

fn share_of(tokens: &[Value], word: &str) -> f64 {
    tokens
        .iter()
        .filter(|token| {
            token["token"]
                .as_str()
                .is_some_and(|text| text.trim().eq_ignore_ascii_case(word))
        })
        .filter_map(|token| token["logprob"].as_f64())
        .map(f64::exp)
        .sum()
}

fn probability_of_yes(reply: &Value) -> Option<f64> {
    let tokens = reply
        .pointer("/choices/0/logprobs/content/0/top_logprobs")?
        .as_array()?;
    let (yes, no) = (share_of(tokens, "yes"), share_of(tokens, "no"));
    let both = yes + no;
    (both > 0.0 && both.is_finite()).then(|| yes / both)
}

pub fn model(body: &str) -> Option<String> {
    let reply: Value = serde_json::from_str(body).ok()?;
    let name = reply["model"].as_str()?;
    (!name.trim().is_empty()).then(|| name.to_owned())
}

pub fn answer(body: &str, corrections: &Corrections) -> LocalAnswer {
    let probability = serde_json::from_str(body)
        .ok()
        .and_then(|reply: Value| probability_of_yes(&reply))
        .map(|raw| corrections.yes(POINT, CORRECTED, raw));
    match probability {
        Some(probability) => LocalAnswer::Said {
            yes: probability >= YES_FROM,
            probability,
        },
        None => LocalAnswer::Unusable {
            error: format!("no yes or no among the likely tokens of the reply: {body}"),
        },
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn reply(tokens: &[(&str, f64)]) -> String {
        let top: Vec<Value> = tokens
            .iter()
            .map(|(token, share)| json!({"token": token, "logprob": share.ln()}))
            .collect();
        json!({"choices": [{"logprobs": {"content": [{"top_logprobs": top}]}}]}).to_string()
    }

    fn said(tokens: &[(&str, f64)]) -> Option<(bool, f64)> {
        match answer(&reply(tokens), &Corrections::default()) {
            LocalAnswer::Said { yes, probability } => {
                Some((yes, (probability * 1000.0).round() / 1000.0))
            }
            LocalAnswer::Unusable { .. } => None,
        }
    }

    #[test]
    fn answer_adds_up_every_spelling_of_yes_and_no() {
        let spellings = [
            ("yes", 0.3),
            (" Yes", 0.1),
            ("no", 0.05),
            ("NO", 0.05),
            ("maybe", 0.4),
        ];
        assert_eq!(said(&spellings), Some((true, 0.8)));
        assert_eq!(said(&[("yes", 0.2), ("no", 0.6)]), Some((false, 0.25)));
        assert_eq!(said(&[("yes", 0.4), ("no", 0.4)]), Some((true, 0.5)));
        assert_eq!(said(&[("no", 0.9)]), Some((false, 0.0)));
    }

    #[test]
    fn answer_is_read_with_the_models_own_correction() -> serde_json::Result<()> {
        let corrections =
            Corrections::read(r#"{"turn_judge": {"corrected": {"a": -2.0, "b": 1.0}}}"#)?;
        let said = answer(&reply(&[("yes", 0.7), ("no", 0.3)]), &corrections);
        assert!(
            matches!(said, LocalAnswer::Said { yes: false, probability } if probability < 0.3),
            "{said:?}"
        );
        Ok(())
    }

    #[test]
    fn answer_without_a_yes_or_no_keeps_the_reply_as_the_error() {
        for body in [
            reply(&[("maybe", 0.9)]),
            json!({"choices": []}).to_string(),
            "<html>".to_owned(),
        ] {
            let LocalAnswer::Unusable { error } = answer(&body, &Corrections::default()) else {
                panic!("{body} gives no answer");
            };
            assert!(error.ends_with(&body), "{error}");
        }
    }
}
