use chrono::{DateTime, TimeZone, Utc};
use serde_json::json;

use super::{Assessment, GuidanceByModel, Report, add, record, render};

fn week_end() -> anyhow::Result<DateTime<Utc>> {
    Utc.with_ymd_and_hms(2026, 11, 9, 0, 0, 0)
        .single()
        .ok_or_else(|| anyhow::anyhow!("invalid test instant"))
}

fn assessed(lesson_id: i64, model: &str, action: &str) -> Assessment {
    Assessment {
        lesson_id,
        project_id: 1,
        revision: 2,
        model: model.to_owned(),
        cohort: "interactive".to_owned(),
        action: action.to_owned(),
        ..Assessment::default()
    }
}

fn report_of(assessments: Vec<Assessment>) -> anyhow::Result<Report> {
    let mut report = Report {
        data: json!({"project_names": [
            {"project_id": 1, "project_uuid": "u1", "project_path": "/work/app"},
        ]}),
        ..Report::default()
    };
    record(Ok(assessments), week_end()?, &mut report);
    Ok(report)
}

#[test]
fn render_before_the_read_adds_nothing() {
    assert!(render(&Report::default()).is_empty());
}

#[tokio::test]
async fn add_with_a_failed_read_keeps_the_report_and_says_so() -> anyhow::Result<()> {
    let pool = sqlx::postgres::PgPoolOptions::new().connect_lazy("postgres://localhost/unused")?;
    pool.close().await;
    let mut report = Report {
        version: 1,
        ..Report::default()
    };

    add(&pool, week_end()?, &mut report).await;

    let GuidanceByModel::Unavailable { error, .. } = &report.model_guidance else {
        anyhow::bail!("a closed pool was read: {:?}", report.model_guidance);
    };
    assert!(!error.is_empty());
    let text = render(&report).join("\n");
    assert!(text.contains(&format!("Not available: {error}.")), "{text}");
    assert!(!text.contains("| Model |"), "{text}");
    let written = serde_json::to_value(&report)?;
    assert_eq!(written["version"], 1);
    assert_eq!(written["findings"][0]["kind"], "model_guidance_failed");
    assert_eq!(written["model_guidance"]["state"], "unavailable");
    assert!(written["model_guidance"].get("assessments").is_none());
    Ok(())
}

#[test]
fn render_without_assessments_states_the_period_and_that_nothing_counted() -> anyhow::Result<()> {
    let report = report_of(Vec::new())?;
    let text = render(&report).join("\n");
    for expected in [
        "over 30 days, from 2026-10-10T00:00:00+00:00 to 2026-11-09T00:00:00+00:00",
        "No eligible lessons had enough evidence to assess in this period.",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in\n{text}");
    }
    assert!(!text.contains("| Model |"), "{text}");
    assert!(report.findings.is_empty());
    Ok(())
}

#[test]
fn render_counts_each_model_version_apart_and_lists_what_changed() -> anyhow::Result<()> {
    let reduced = Assessment {
        earlier: 3,
        without: 5,
        with: 4,
        ..assessed(7, "model-a-2", "reduce")
    };
    let restored = Assessment {
        without: 2,
        losses: 1,
        ..assessed(7, "model-a-1", "restore")
    };
    let compared = Assessment {
        project_id: 9,
        earlier: 2,
        ..assessed(8, "model-a-2", "compare")
    };
    let sparse = assessed(6, "model-a-2", "keep");
    let text = render(&report_of(vec![compared, sparse, restored, reduced])?).join("\n");

    for expected in [
        "| model-a-1 | 0 | 0 | 1 | 0 | 0 |\n| model-a-2 | 1 | 0 | 0 | 1 | 1 |",
        concat!(
            "| /work/app | 7 | 2 | model-a-2 (interactive) | 3 | 5 | 4 | 0 | offers it about 1 time in 5 |\n",
            "| /work/app | 7 | 2 | model-a-1 (interactive) | 0 | 2 | 0 | 1 | as usual after a loss |\n",
            "| project 9 | 8 | 2 | model-a-2 (interactive) | 2 | 0 | 0 | 0 | withholds it about 1 time in 10 |",
        ),
        "what these counts tell us about cause and effect",
        "Actual deliveries are recorded separately",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in\n{text}");
    }
    assert!(!text.contains("| /work/app | 6 |"), "{text}");
    Ok(())
}

#[test]
fn render_past_the_shown_lessons_counts_the_rest() -> anyhow::Result<()> {
    let many = (0..23)
        .map(|id| assessed(id, "model-a-2", "reduce"))
        .collect();
    let text = render(&report_of(many)?).join("\n");
    assert!(
        text.contains("| model-a-2 | 23 | 0 | 0 | 0 | 0 |"),
        "{text}"
    );
    assert!(
        text.contains("- 3 more are in the JSON report under model_guidance."),
        "{text}"
    );
    Ok(())
}

#[test]
fn report_file_holds_every_assessment_with_its_period() -> anyhow::Result<()> {
    let sparse = Assessment {
        earlier: 1,
        ..assessed(6, "model-a-2", "keep")
    };
    let written = serde_json::to_value(report_of(vec![sparse])?)?;
    assert_eq!(
        written["model_guidance"],
        json!({
            "state": "read",
            "from": "2026-10-10T00:00:00+00:00",
            "until": "2026-11-09T00:00:00+00:00",
            "assessments": [{
                "lesson_id": 6, "project_id": 1, "revision": 2, "model": "model-a-2", "cohort": "interactive",
                "earlier": 1, "without": 0, "with": 0, "losses": 0, "action": "keep",
            }],
        })
    );
    Ok(())
}

#[test]
fn render_keeps_task_results_separate_from_actions_and_roles() -> anyhow::Result<()> {
    let trial = Assessment {
        checked: 3,
        checked_absent: 5,
        checked_given: 2,
        ..assessed(4, "model-a-2", "reduce")
    };
    let role = Assessment {
        cohort: "stage/role/author".into(),
        other_absent: 2,
        other_given: 1,
        ..assessed(5, "model-a-2", "match_role")
    };
    let sparse = Assessment {
        checked: 1,
        ..assessed(6, "model-a-2", "keep")
    };
    let report = report_of(vec![trial, role, sparse])?;
    let text = render(&report).join("\n");
    for expected in [
        "| model-a-2 | 1 | 1 | 0 | 0 | 1 |",
        "Whether the model used the advice is unknown.",
        "Ordinary delivery | Trial without hint | Trial with hint",
        "| /work/app | 4 | 2 | model-a-2 (interactive) | 3 | 5 | 2 | 0 | offers it about 1 time in 5 |",
        "| /work/app | 6 | 2 | model-a-2 (interactive) | 1 | 0 | 0 | 0 | as usual |",
        "These hints concern another role.",
        "| /work/app | 5 | 2 | model-a-2 (stage) | author | 2 | 1 | 0 | offers it about 1 time in 5 for this role |",
    ] {
        assert!(text.contains(expected), "missing {expected:?} in\n{text}");
    }
    assert!(!text.contains("Before the hint"), "{text}");
    let written = serde_json::to_value(&report)?;
    let rows = &written["model_guidance"]["assessments"];
    assert_eq!(rows[0]["checked"], 3);
    assert_eq!(rows[0]["checked_absent"], 5);
    assert_eq!(rows[0]["checked_given"], 2);
    assert_eq!(rows[0]["with"], 0);
    assert_eq!(rows[0]["without"], 0);
    assert_eq!(rows[1]["other_absent"], 2);
    assert_eq!(rows[1]["other_given"], 1);
    assert_eq!(rows[1]["cohort"], "stage/role/author");
    Ok(())
}
