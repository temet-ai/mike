use super::*;
use crate::lesson_cache::snapshot::LessonSnapshot;
use crate::lesson_delivery::{DeliveredLesson, supply_tally::SupplyTally};
use crate::llm::decisions::asked_for::{self, AskedFor};
use crate::reminders::supply_floor::rows_tests::{self, ready_session_in_project, shared_db};
use crate::store::persistence::test_support::seed_project;
use mike_base::session_state::client_model;
use uuid::Uuid;

const TEXT: &str = "When reviewing a PR, run `scripts/compare-logs` to see changed checks.";
const MODEL: &str = "model-6.3";

fn observed(n: usize) -> Observation {
    Observation {
        lesson_id: 1,
        project_id: 2,
        revision: 1,
        text: TEXT.into(),
        kind: "convention".into(),
        source: "judge".into(),
        audience: Some("any".into()),
        audience_role: None,
        model: MODEL.into(),
        cohort: "interactive".into(),
        family: format!("issue:{n}"),
        at: DateTime::<Utc>::UNIX_EPOCH,
        basis: if n < 2 { Basis::Sent } else { Basis::Withheld },
        outcome: Outcome::Did,
    }
}

fn results(
    rows: Vec<Observation>,
) -> Vec<(
    Assessment,
    Option<crate::lesson_cache::snapshot::ModelOffer>,
)> {
    policy::assess(
        rows,
        DateTime::<Utc>::UNIX_EPOCH + chrono::Duration::days(1),
    )
}

fn actions(rows: Vec<Observation>) -> Vec<String> {
    results(rows).into_iter().map(|(r, _)| r.action).collect()
}

#[test]
fn one_task_counts_once_and_a_miss_or_correction_restores_delivery() {
    let rows: Vec<_> = (0..7).map(observed).collect();
    assert_eq!(actions(rows.clone()), ["reduce"]);
    let mut repeated = vec![observed(2); 12];
    assert_eq!(actions(repeated.clone()), ["keep"]);
    repeated.push(observed(3));
    assert_eq!(actions(repeated), ["compare"]);
    for outcome in [
        Outcome::Missed,
        Outcome::DidThenCorrected,
        Outcome::MissedThenCorrected,
    ] {
        let mut updated = rows.clone();
        updated.push(Observation {
            outcome,
            ..observed(6)
        });
        assert_eq!(actions(updated), ["restore"]);
    }
    let mut overlapping = rows.clone();
    overlapping.push(Observation {
        basis: Basis::Supplied,
        ..observed(6)
    });
    assert_eq!(actions(overlapping), ["compare"]);
    assert!(
        policy::assess(
            rows,
            DateTime::<Utc>::UNIX_EPOCH + chrono::Duration::days(31)
        )
        .is_empty()
    );
}

#[test]
fn neither_success_after_help_nor_preexisting_action_proves_independence() {
    for basis in [Basis::Earlier, Basis::Supplied] {
        let rows = (0..20)
            .map(|n| Observation {
                basis,
                ..observed(n)
            })
            .collect();
        assert_eq!(actions(rows), ["compare"]);
    }
    let separated = [
        Observation {
            model: "model-6.4".into(),
            ..observed(6)
        },
        Observation {
            revision: 2,
            ..observed(6)
        },
        Observation {
            project_id: 3,
            ..observed(6)
        },
        Observation {
            cohort: "stage".into(),
            ..observed(6)
        },
    ];
    for different in separated {
        let rows = (0..6).map(observed).chain([different]).collect();
        assert!(!actions(rows).contains(&"reduce".to_owned()));
    }
}

#[test]
fn no_offer_for_protected_advice_or_a_model_alias() {
    for one in [
        Observation {
            model: "opus".into(),
            ..observed(6)
        },
        Observation {
            source: "operator".into(),
            ..observed(6)
        },
        Observation {
            kind: "warning".into(),
            ..observed(6)
        },
        Observation {
            text: "Ask for permission to restart.".into(),
            ..observed(6)
        },
        Observation {
            text: "Keep credentials private.".into(),
            ..observed(6)
        },
    ] {
        assert!(results(vec![one]).is_empty());
    }
}

#[tokio::test]
async fn an_offer_can_stay_back_for_one_model_and_still_go_to_the_next() -> anyhow::Result<()> {
    let db = shared_db().await?;
    let persist = db.persist().await?;
    let project = seed_project(persist.pool(), &format!("/model/{}", Uuid::new_v4())).await?;
    let session = ready_session_in_project(&persist, project).await?;
    let (mut snap, lesson) = prepared(&persist, project).await?;
    let lesson_id = lesson.id;
    let server = rows_tests::stub(200, rows_tests::reply(&[])).await;
    let decider = rows_tests::decider(&server, &persist);
    for (model, should_send) in [
        (MODEL, false),
        ("model-6.4", true),
        ("alias", true),
        (MODEL, true),
    ] {
        if model == MODEL && should_send {
            let guidance = Arc::get_mut(&mut snap.model_guidance)
                .ok_or_else(|| anyhow::anyhow!("shared snapshot"))?;
            for (family, _) in guidance.families.values_mut() {
                *family = task_for(&lesson, true)?;
            }
        }
        let mut rows = vec![lesson.clone()];
        let mut tally = SupplyTally {
            supplied: 1,
            ..Default::default()
        };
        let call = async {
            filter(
                &snap,
                (&session, Some(project), ""),
                Some(&decider),
                &mut tally,
                &mut rows,
                |l| Some(l.into()),
            )
            .await;
        };
        let call = client_model::within(&session, Some(model), call);
        asked_for::within(AskedFor::Prompt(Uuid::new_v4()), call).await;
        assert_eq!(!rows.is_empty(), should_send);
        assert_eq!(tally.supplied, i32::from(should_send));
        assert_eq!(
            tally.model_assignments.len(),
            usize::from(should_send && model == MODEL)
        );
    }
    crate::llm::decisions::trace::settled(&persist).await;
    let draws = async {
        loop {
            let stored:Vec<bool>=sqlx::query_scalar("SELECT drawn FROM decisions.lesson_draws WHERE lesson_id=$1 AND stage='model_need' AND chance=0.2 ORDER BY drawn")
                .bind(lesson_id).fetch_all(persist.pool()).await?;
            if stored.len() >= 2 {
                return anyhow::Ok(stored);
            }
            tokio::task::yield_now().await;
        }
    };
    assert_eq!(
        tokio::time::timeout(Duration::from_secs(5), draws).await??,
        [false, true]
    );
    test_role(&mut snap, &session, &decider, (project, lesson)).await?;
    crate::llm::decisions::trace::settled(&persist).await;
    assert!(rows_tests::asked_bodies(&server).await.is_empty());
    Ok(())
}

fn task_for(lesson: &DeliveredLesson, drawn: bool) -> anyhow::Result<String> {
    (0..200)
        .map(|n| format!("run:{n}"))
        .find(|family| offer::send(family, MODEL, lesson.into(), 0.2) == drawn)
        .ok_or_else(|| anyhow::anyhow!("missing task"))
}

async fn prepared(
    persist: &PersistHandle,
    project: i64,
) -> anyhow::Result<(LessonSnapshot, DeliveredLesson)> {
    let lesson_id: i64 = sqlx::query_scalar(
        "INSERT INTO memory.lessons(project_id, kind_id, text, stage_id)
         SELECT $1,k.id,$2,s.id FROM memory.lesson_kinds k, memory.lesson_stages s
          WHERE k.code='convention' AND s.code='daily' RETURNING id",
    )
    .bind(project)
    .bind(TEXT)
    .fetch_one(persist.pool())
    .await?;
    let mut snap =
        LessonSnapshot::from_pairs([(project, vec![("convention".to_owned(), TEXT.to_owned())])]);
    let lesson = snap
        .by_project
        .get_mut(&project)
        .and_then(|v| v.first_mut())
        .ok_or_else(|| anyhow::anyhow!("missing lesson"))?;
    lesson.id = lesson_id;
    let lesson = DeliveredLesson::of(lesson);
    let mut active = families(persist.pool(), vec![project], Utc::now()).await?;
    let (family, cohort) = active
        .values_mut()
        .next()
        .ok_or_else(|| anyhow::anyhow!("missing family"))?;
    let offer = results((0..7).map(observed).collect())
        .pop()
        .and_then(|(_, offer)| offer)
        .ok_or_else(|| anyhow::anyhow!("missing reduction"))?;
    let key = (lesson_id, MODEL.to_owned(), cohort.clone());
    *family = task_for(&lesson, false)?;
    let mut guidance = ModelGuidance {
        read_at: Some(Instant::now()),
        families: active,
        ..ModelGuidance::default()
    };
    guidance.offers.insert(
        key,
        crate::lesson_cache::snapshot::ModelOffer {
            project_id: project,
            ..offer
        },
    );
    snap.model_guidance = Arc::new(guidance);
    Ok((snap, lesson))
}

#[test]
fn checked_work_can_start_a_trial_but_only_draws_can_complete_it() {
    let row = |n, basis| Observation {
        basis,
        ..observed(n)
    };
    let mut rows = vec![row(0, Basis::Checked), row(1, Basis::Checked)];
    assert_eq!(actions(rows.clone()), ["keep"]);
    rows.extend((2..12).map(|n| row(n, Basis::Checked)));
    assert_eq!(actions(rows.clone()), ["compare"]);
    rows.extend((12..17).map(|n| row(n, Basis::CheckedAbsent)));
    rows.push(row(17, Basis::CheckedGiven));
    rows.push(row(17, Basis::CheckedGiven));
    assert_eq!(actions(rows.clone()), ["compare"]);
    rows.push(row(18, Basis::CheckedGiven));
    let (report, offer) = results(rows.clone()).remove(0);
    assert_eq!(report.action, "reduce");
    assert_eq!(offer.map(|o| o.chance), Some(0.2));
    assert_eq!((report.with, report.without, report.earlier), (0, 0, 0));
    rows.push(Observation {
        outcome: Outcome::Missed,
        ..row(12, Basis::CheckedAbsent)
    });
    let (report, offer) = results(rows).remove(0);
    assert!(offer.is_none());
    assert_eq!(report.losses, 1);
    assert_eq!(report.action, "restore");
}

#[test]
fn a_role_loss_disables_its_general_fallback_but_not_other_roles() {
    let mut work: Vec<_> = (0..7).map(observed).collect();
    for role in ["author", "reviewer"] {
        for n in 0..3 {
            work.push(Observation {
                cohort: roles::key("interactive", role),
                basis: if n == 2 {
                    Basis::OtherGiven
                } else {
                    Basis::OtherAbsent
                },
                ..observed(n)
            });
        }
    }
    assert_eq!(
        actions(work.clone()),
        ["reduce", "match_role", "match_role"]
    );
    work.push(Observation {
        cohort: roles::key("interactive", "reviewer"),
        outcome: Outcome::Missed,
        ..observed(4)
    });
    assert_eq!(actions(work.clone()), ["restore", "match_role", "restore"]);
    work.push(Observation {
        outcome: Outcome::MissedThenCorrected,
        ..observed(4)
    });
    assert_eq!(actions(work), ["restore", "restore", "restore"]);
}

#[test]
fn another_role_requires_an_explicit_assignment_and_a_different_task() {
    let lesson = "When refining a ticket, name the files it touches.";
    let prompt = "Work on app#27: Fix a lamp.\nYou are the author of app#27. Its refiner, reviewer and arbiter are the other agents of this issue.";
    assert_eq!(roles::assignment(prompt), Some(("author", "app#27")));
    assert!(roles::wrong_role(lesson, prompt));
    assert!(!roles::wrong_role(lesson, &prompt.replace("refiner, ", "")));
    assert!(!roles::wrong_role(
        lesson,
        &format!("{prompt} Also refine the ticket.")
    ));
    assert!(roles::assignment(&format!("{prompt}\n{prompt}")).is_none());
}

async fn test_role(
    snap: &mut LessonSnapshot,
    session: &str,
    decider: &crate::llm::decisions::point::Decider,
    (project, lesson): (i64, DeliveredLesson),
) -> anyhow::Result<()> {
    let guidance =
        Arc::get_mut(&mut snap.model_guidance).ok_or_else(|| anyhow::anyhow!("shared snapshot"))?;
    let ((id, model, cohort), entry) = guidance
        .offers
        .drain()
        .next()
        .ok_or_else(|| anyhow::anyhow!("no offer"))?;
    guidance
        .offers
        .insert((id, model, roles::key(&cohort, "refiner")), entry);
    let issue = (1..100)
        .map(|n| format!("app#{n}"))
        .find(|name| !offer::send(&format!("issue:{name}"), MODEL, (&lesson).into(), 0.2))
        .ok_or_else(|| anyhow::anyhow!("no hold"))?;
    let asked = format!(
        "Refine the issue {issue}: Fix a lamp.\nYou are the refiner of {issue}. Its author, reviewer and arbiter are the other agents of this issue."
    );
    for (prompt, expected) in [
        ("Refine a ticket.".to_owned(), 1),
        (asked.replace("refiner of", "author of"), 1),
        (format!("{asked} Also review the pull request."), 1),
        (asked, 0),
    ] {
        let mut lessons = vec![lesson.clone()];
        let mut tally = SupplyTally {
            supplied: 1,
            ..Default::default()
        };
        let future = filter(
            snap,
            (session, Some(project), &prompt),
            Some(decider),
            &mut tally,
            &mut lessons,
            |l| Some(l.into()),
        );
        let call = client_model::within(session, Some(MODEL), future);
        asked_for::within(AskedFor::Prompt(Uuid::new_v4()), call).await;
        assert_eq!(lessons.len(), expected, "{prompt}");
    }
    Ok(())
}
