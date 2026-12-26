use serde_json::{Value, json};

use crate::eval_labels::{Api, api};
use crate::eval_runs_review::{Seeded, get, seed};
use crate::turn_facts::{Fixture, attach, fixture};
use crate::turn_verdicts_db::leave_out;

const ASKED: &str = "what the operator asked";
const ANSWERED: &str = "what the session answered";
const REPLIED: &str = "what the operator replied";
const QUOTED: &str = "quoted in the";
const WORDS_OF_A_VERDICT: [&str; 3] = ["input_text", "rationale", "unmet_ask"];

async fn say(f: &Fixture, s: &Seeded) -> anyhow::Result<()> {
    attach(f, s.b, &[502]).await?;
    sqlx::query(
        "UPDATE memory.operator_turns t
            SET user_prompt = said.prompt, final_assistant_text = said.answer
           FROM (VALUES ($1::bigint, $3, $4), ($2, $5, NULL)) AS said (id, prompt, answer)
          WHERE t.id = said.id",
    )
    .bind(s.a)
    .bind(s.b)
    .bind(ASKED)
    .bind(ANSWERED)
    .bind(REPLIED)
    .execute(f.handle.pool())
    .await?;
    sqlx::query(
        "UPDATE memory.turn_verdicts
            SET input_text = $2 || ' input', rationale = $2 || ' rationale',
                unmet_ask = $2 || ' unmet ask', next_genuine_request_id = 502
          WHERE operator_turn_id = $1",
    )
    .bind(s.a)
    .bind(QUOTED)
    .execute(f.handle.pool())
    .await?;
    sqlx::query(
        "UPDATE eval.labels
            SET evidence = $2 || ' evidence', note = $2 || ' note',
                provenance = jsonb_build_object('adjudicated', true, 'operator_quote', $2 || ' quote',
                                                'A', jsonb_build_object('evidence', $2 || ' answer of A')),
                verdict_snapshot = jsonb_build_object('outcome', 'shipped', 'rationale', $2 || ' snapshot')
          WHERE operator_turn_id = $1",
    )
    .bind(s.a)
    .bind(QUOTED)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn take_back(f: &Fixture) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE eval.population_exclusions SET withdrawn_at = now()
          WHERE session_id = $1 AND withdrawn_at IS NULL",
    )
    .bind(f.session_id)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

async fn leave_out_the_session(f: &Fixture, turn: i64) -> anyhow::Result<()> {
    leave_out(f, turn).await?;
    sqlx::query(
        "UPDATE eval.population_exclusions SET operator_turn_id = NULL
          WHERE operator_turn_id = $1 AND withdrawn_at IS NULL",
    )
    .bind(turn)
    .execute(f.handle.pool())
    .await?;
    Ok(())
}

fn holds(served: &Value) -> [bool; 4] {
    let whole = served.to_string();
    [ASKED, ANSWERED, REPLIED, QUOTED].map(|text| whole.contains(text))
}

fn states(detail: &Value) -> Value {
    ["prompt_state", "assistant_state", "next_message_state"]
        .into_iter()
        .map(|key| detail["context"][key].clone())
        .collect()
}

async fn queue_holds(api: &Api, run: i64, turns: &[i64], case: &str) -> anyhow::Result<()> {
    let every = format!("/api/eval/runs/{run}/items?include=review");
    let route = format!("{every}&review=uncertain");
    let (_, every) = get(api, &every).await?;
    let (status, queue) = get(api, &route).await?;
    assert_eq!(status, 200, "{case}");
    let ids = |page: &Value| -> Vec<i64> {
        let items = page["items"].as_array().into_iter().flatten();
        items
            .filter_map(|item| item["operator_turn_id"].as_i64())
            .collect()
    };
    for page in [&queue, &every] {
        assert_eq!(ids(page), turns, "{case}");
        assert_eq!(page["total"], json!(turns.len()), "{case}");
    }
    if let Some((last, before)) = turns.split_last() {
        let route = format!("{route}&limit=1&offset={}", before.len());
        let (_, page) = get(api, &route).await?;
        assert_eq!(ids(&page), [*last], "{case}: the last one counted");
    }
    Ok(())
}

#[tokio::test]
async fn words_of_a_left_out_turn_are_in_no_part_of_its_review() -> anyhow::Result<()> {
    let Some(f) = fixture().await? else {
        return Ok(());
    };
    let s = seed(&f).await?;
    say(&f, &s).await?;
    let api = api(&f).await?;
    let review = format!("/api/eval/runs/{}/items/{}/review", s.run_id, s.a);
    let beside = [
        format!("/api/eval/runs/{}/items?include=verdict", s.run_id),
        format!("/api/eval/labels?turn_id={}", s.a),
        format!("/api/operator-turns/{}/verdicts", s.a),
    ];
    let (here, out) = ("present", "left_out");
    for (left_out, whole_session, words, said) in [
        (vec![], false, [true, true, true, true], [here, here, here]),
        (
            vec![s.c],
            false,
            [true, true, true, true],
            [here, here, here],
        ),
        (
            vec![s.b],
            false,
            [true, true, false, false],
            [here, here, out],
        ),
        (
            vec![s.a],
            false,
            [false, false, true, false],
            [out, out, here],
        ),
        (vec![s.a, s.b], false, [false; 4], [out; 3]),
        (vec![s.c], true, [false; 4], [out; 3]),
        (vec![], false, [true, true, true, true], [here, here, here]),
    ] {
        for turn in &left_out {
            if whole_session {
                leave_out_the_session(&f, *turn).await?;
            } else {
                leave_out(&f, *turn).await?;
            }
        }
        let case = format!("{left_out:?}, whole session: {whole_session}");
        let is_out = |turn: i64| whole_session || left_out.contains(&turn);
        let queued: Vec<i64> = [(s.a, s.b), (s.b, s.b), (s.c, s.c)]
            .into_iter()
            .filter(|(turn, reply)| !is_out(*turn) && !is_out(*reply))
            .map(|(turn, _)| turn)
            .collect();
        queue_holds(&api, s.run_id, &queued, &case).await?;
        let (status, detail) = get(&api, &review).await?;
        assert_eq!(status, 200, "{case}");
        assert_eq!(holds(&detail), words, "{case}: {detail}");
        assert_eq!(states(&detail), json!(said), "{case}");
        let is_quoted = words[3];
        assert_eq!(detail["labels"]["words_are_left_out"], !is_quoted, "{case}");
        let verdict = &detail["item"]["verdict"];
        assert_eq!(verdict.get("search_tsv"), None, "{case}");
        assert!(
            WORDS_OF_A_VERDICT
                .iter()
                .all(|key| verdict[*key].is_null() != is_quoted),
            "{case}"
        );
        for route in &beside {
            let (status, served) = get(&api, route).await?;
            assert_eq!(status, 200, "{route}");
            assert_eq!(holds(&served)[3], is_quoted, "{case}: {route}");
        }
        assert_eq!(detail["item"]["gold_reaction"], "corrected", "{case}");
        let label = &detail["labels"]["run_gold"][0];
        assert_eq!(label["label"], "corrected", "{case}");
        assert_eq!(label["provenance"]["adjudicated"], true, "{case}");
        assert_eq!(label["verdict_snapshot"]["outcome"], "shipped", "{case}");
        take_back(&f).await?;
    }
    api.stop();
    f.db.cleanup().await?;
    Ok(())
}
