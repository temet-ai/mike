use super::*;
use crate::llm::decisions::NoulCriteria;

fn request(questions: Vec<(&str, Question)>) -> DecisionRequest {
    DecisionRequest {
        model: "local/small-1".to_owned(),
        state: json!({"longer": 1, "a": "x"}),
        questions: questions
            .into_iter()
            .map(|(key, question)| (key.to_owned(), question))
            .collect(),
    }
}

fn choice(keys: &[&str]) -> Question {
    Question::Choice {
        instructions: "Which?".to_owned(),
        criteria: keys
            .iter()
            .map(|key| ((*key).to_owned(), format!("means {key}")))
            .collect(),
    }
}

fn done() -> Question {
    Question::Noul {
        instructions: "Is it done?".to_owned(),
        criteria: NoulCriteria {
            yes: "It is.".to_owned(),
            no: "It is not.".to_owned(),
        },
    }
}

#[test]
fn a_sheet_holds_the_stored_text_and_every_question_with_its_options_in_stored_order()
-> anyhow::Result<()> {
    let level = Question::Score {
        instructions: "How much?".to_owned(),
        criteria: vec!["none".to_owned(), "all".to_owned()],
    };
    let asked = request(vec![
        ("done", done()),
        ("level", level),
        ("which", choice(&["other", "new"])),
    ]);
    assert_eq!(
        serde_json::to_string(&Sheet::of(&asked, 1_000)?)?,
        concat!(
            r#"{"state":"{\"a\": \"x\", \"longer\": 1}","questions":{"#,
            r#""done":{"type":"noul","instructions":"Is it done?","criteria":{"true":"It is.","false":"It is not."}},"#,
            r#""level":{"type":"score","instructions":"How much?","criteria":["none","all"]},"#,
            r#""which":{"type":"choice","instructions":"Which?","criteria":{"new":"means new","other":"means other"}}}}"#,
        )
    );
    Ok(())
}

#[test]
fn pieces_start_as_the_whole_text_does_and_a_short_rest_is_left_to_the_question()
-> anyhow::Result<()> {
    let of = |letters: usize| {
        let mut asked = request(vec![("done", done())]);
        asked.state = json!("é".repeat(letters));
        Sheet::of(&asked, 1_000)
    };
    let sheet = of(250)?;
    let pieces: Vec<Sheet> = sheet.pieces(100).collect();
    let lengths: Vec<usize> = pieces.iter().map(|p| p.state.chars().count()).collect();
    assert_eq!(lengths, [100, 200]);
    assert!(
        pieces
            .iter()
            .all(|piece| sheet.state.starts_with(&piece.state))
    );
    assert_eq!(of(98)?.pieces(100).count(), 0);
    Ok(())
}

#[test]
fn a_reply_becomes_answers_with_the_corrections_of_the_model_applied() -> anyhow::Result<()> {
    let level = Question::Score {
        instructions: "How much?".to_owned(),
        criteria: vec!["none".to_owned(), "half".to_owned(), "all".to_owned()],
    };
    let asked = request(vec![
        ("done", done()),
        ("level", level),
        ("which", choice(&["other", "new"])),
    ]);
    let reply = json!({
        "answers": {
            "done": {"type": "noul", "noul": 0.4},
            "level": {"type": "score", "probabilities": {"0": 0.2, "1": 0.8, "2": 0.0}},
            "which": {"type": "choice", "probabilities": {"new": 0.3, "other": 0.7}},
        },
        "usage": {"input_tokens": 90},
    });
    let corrections = Corrections::read(r#"{"p": {"done": {"a": 2.0, "b": 1.0}}}"#)?;
    let read = read(&corrections, "p", &asked, &reply)?;
    assert!(read["done"].answer.noul().is_some_and(|yes| yes > 0.8));
    assert_eq!(read["done"].raw, json!({"yes": 0.4}));
    assert!(
        matches!(&read["level"].answer, Answer::Score { score, .. } if (score - 0.8).abs() < 1e-9)
    );
    assert!(matches!(&read["which"].answer, Answer::Choice { choice, .. } if choice == "other"));
    assert_eq!(read.values().map(|r| r.tokens).sum::<i32>(), 90);
    Ok(())
}

#[test]
fn a_question_without_an_answer_is_an_error_that_names_it() {
    let read = read(
        &Corrections::default(),
        "p",
        &request(vec![("done", done())]),
        &json!({"answers": {}}),
    );
    assert!(read.is_err_and(|error| error.to_string().contains("`done`")));
}
