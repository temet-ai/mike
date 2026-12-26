use serde_json::json;

use super::super::case::{Case, Inputs};
use super::super::dialogue_fit::choose;
use super::super::offered::Offered;
use super::super::policy::Policy;
use super::{Vector, WIDTH, project, projected};
use crate::llm::decisions::{NoulCriteria, Question};

fn prompt() -> Vector {
    let mut values = vec![0.0; 768];
    values[0] = 3.;
    values[1] = 4.;
    values[WIDTH] = 19.;
    Vector {
        role: "prompt".into(),
        chunks: vec!["please".into(), "start".into()],
        vector: json!(values).to_string(),
    }
}

#[test]
fn reader_vectors_match_the_exact_role_and_encoder_width() -> anyhow::Result<()> {
    let role = json!({"operator_request":"please start"});
    let vector = project(&role, &prompt()).ok_or_else(|| anyhow::anyhow!("no projection"))?;
    assert_eq!(vector.len(), WIDTH);
    assert_eq!(vector["gemma128_v1.prompt.000"], 0.6);
    assert_eq!(vector["gemma128_v1.prompt.001"], 0.8);
    for bad in [
        json!({"operator_request":"please restart"}),
        json!({"operator_request":"please start now"}),
        json!({"operator_request":"please start","program_request":"please start"}),
        json!({"assistant_turn_end":"please start"}),
    ] {
        assert!(project(&bad, &prompt()).is_none());
    }
    for bad in [json!([1, 2]), json!(vec![0.0; 768])] {
        assert!(
            project(
                &role,
                &Vector {
                    vector: bad.to_string(),
                    ..prompt()
                }
            )
            .is_none()
        );
    }
    Ok(())
}

#[test]
fn reader_inputs_preserve_cues_and_skip_receipt_axes() -> anyhow::Result<()> {
    let role = json!({"program_request":"please start", "_learning":{
        "delivery":{"done":1},"check_happened":{"passed":1}
    }});
    let question = Question::Noul {
        instructions: "Did it happen?".into(),
        criteria: NoulCriteria {
            yes: "yes".into(),
            no: "no".into(),
        },
    };
    let questions = [
        ("delivery".to_owned(), question.clone()),
        ("check_happened".to_owned(), question),
    ]
    .into();
    let result =
        projected(&role, &questions, &[prompt()]).ok_or_else(|| anyhow::anyhow!("no vectors"))?;
    assert_eq!(result["delivery"]["done"], 1);
    assert_eq!(result["delivery"]["gemma128_v1.prompt.001"], 0.8);
    assert_eq!(result["check_happened"], json!({"passed":1}));
    assert!(projected(&role, &questions, &[]).is_none());
    Ok(())
}

fn case(at: usize) -> Case {
    let target = at.is_multiple_of(2);
    let vector = if target { 0.9 } else { -0.9 };
    let inputs = Inputs::Plain(
        [
            ("gemma128_v1.prompt.000".into(), vector),
            ("noise".into(), (at % 3) as f64),
        ]
        .into(),
    );
    Case {
        id: at as i64,
        item_key: format!("turn:{at}"),
        source: "blind_check".into(),
        source_version: 1,
        group: at,
        group_name: format!("session:{at}"),
        decided_at: chrono::DateTime::UNIX_EPOCH,
        known_at: chrono::DateTime::UNIX_EPOCH,
        inputs,
        target: target.to_string(),
        incumbent: Some("true".into()),
        reserved: false,
        whole_point: true,
        answerer: None,
        ask: None,
        offered: Offered::YesNo,
        beside: None,
    }
}

#[test]
fn calibration_can_reject_a_contextual_head_and_missing_vectors_defer() -> anyhow::Result<()> {
    let train: Vec<_> = (0..16).map(case).collect();
    let train: Vec<_> = train.iter().collect();
    let mut calibration: Vec<_> = (16..24).map(case).collect();
    let plan = Policy {
        min_class_examples: 4,
        ..Policy::default()
    };
    let choose_on = |held: &[Case]| {
        choose(&train, &held.iter().collect::<Vec<_>>(), &plan)
            .ok_or_else(|| anyhow::anyhow!("no classifier"))
    };
    let (fitted, result) = choose_on(&calibration)?;
    assert_eq!(
        result.as_ref().and_then(|s| s["selected"].as_bool()),
        Some(true)
    );
    assert_eq!(
        fitted.model.tell(&case(24).inputs).map(|t| t.answer),
        Some("true".into())
    );
    assert!(
        fitted
            .model
            .tell(&Inputs::Plain([("noise".into(), 1.)].into()))
            .is_none()
    );
    for row in &mut calibration {
        row.target = (row.target == "false").to_string();
    }
    let (ordinary, result) = choose_on(&calibration)?;
    assert_eq!(
        result.as_ref().and_then(|s| s["selected"].as_bool()),
        Some(false)
    );
    assert_ne!(ordinary.model.digest(), fitted.model.digest());
    Ok(())
}
