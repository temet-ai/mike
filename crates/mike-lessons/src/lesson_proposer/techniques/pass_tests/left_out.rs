use super::*;
use crate::lesson_shape::assess;
use crate::store::persistence::lessons::proposals::worked_examples::NewExample;

pub(super) struct Mark {
    pub(super) name: &'static str,
    set: &'static str,
    clear: &'static str,
}

pub(super) const LEFT_OUT: [Mark; 3] = [
    Mark {
        name: "the operator redirected the turn",
        set: "UPDATE memory.operator_turns SET reaction = 'redirected' WHERE session_id = $1",
        clear: "UPDATE memory.operator_turns SET reaction = NULL WHERE session_id = $1",
    },
    Mark {
        name: "evaluations leave the session out",
        set: "WITH batch AS (
                  INSERT INTO eval.import_batches (source_key, manifest, counts, imported_by)
                  VALUES (gen_random_uuid()::text, '{}', '{}', 'test') RETURNING id)
              INSERT INTO eval.population_exclusions (session_id, reason, import_batch_id)
              SELECT $1, 'probe_prompt', batch.id FROM batch",
        clear: "UPDATE eval.population_exclusions SET withdrawn_at = now() WHERE session_id = $1",
    },
    Mark {
        name: "the first turn is held out to test mike",
        set: "INSERT INTO eval.turn_splits (operator_turn_id, split, split_reason)
              SELECT min(id), 'holdout', 'hash' FROM memory.operator_turns WHERE session_id = $1",
        clear: "DELETE FROM eval.turn_splits held USING memory.operator_turns t
                 WHERE t.id = held.operator_turn_id AND t.session_id = $1",
    },
];

impl World {
    async fn run(&self, statement: &'static str, session_id: i64) -> anyhow::Result<()> {
        let done = sqlx::query(statement)
            .bind(session_id)
            .execute(self.handle.pool())
            .await?;
        anyhow::ensure!(done.rows_affected() > 0, "nothing changed: {statement}");
        Ok(())
    }

    pub(super) async fn leave_out(&self, mark: &Mark, session_id: i64) -> anyhow::Result<()> {
        self.run(mark.set, session_id).await
    }

    pub(super) async fn take_back(&self, mark: &Mark, session_id: i64) -> anyhow::Result<()> {
        self.run(mark.clear, session_id).await
    }
}

fn draft_for(find: WorkedFind) -> anyhow::Result<SavedExample> {
    Ok(SavedExample {
        find,
        draft: serde_json::from_value(drafted(""))?,
        model: "test-model".to_owned(),
        cost_usd: None,
        generation_id: None,
    })
}

async fn refused_until_restored(
    world: &World,
    saved: &SavedExample,
    mark: &Mark,
) -> anyhow::Result<()> {
    let lessons = world.handle.lessons();
    assert!(
        !lessons.worked_find_stands(&saved.find).await?,
        "{}",
        mark.name
    );
    let (text, topic) = (saved.draft.text(), saved.draft.topic());
    let example = NewExample {
        text: &text,
        topic: &topic,
        embedding: &axis(),
        embedding_model: EMBEDDER,
        shape: &assess(&text, Some(&topic), 400),
        disagrees_with: &[],
        reason: "",
    };
    let created = lessons.create_worked_example(saved, example).await?;
    assert_eq!(created, None, "{}", mark.name);

    world.take_back(mark, saved.find.session_id).await?;
    assert!(
        lessons.worked_find_stands(&saved.find).await?,
        "{}",
        mark.name
    );
    Ok(())
}

async fn first_turn_held_out_after_drafting(world: &World) -> anyhow::Result<()> {
    let lessons = world.handle.lessons();
    let find = world.recovered_find().await?;
    let found = vec![find.clone()];
    assert_eq!(lessons.unread_worked_finds(found.clone()).await?, found);
    let saved = draft_for(find)?;
    lessons.save_worked_draft(&saved).await?;

    let mark = &LEFT_OUT[2];
    world.leave_out(mark, saved.find.session_id).await?;
    let mut pending = lessons.pending_worked_drafts(1).await?;
    let reloaded = pending
        .pop()
        .ok_or_else(|| anyhow::anyhow!("missing the saved draft"))?;
    assert_eq!(reloaded, saved);
    refused_until_restored(world, &reloaded, mark).await
}

#[tokio::test]
async fn a_turn_that_is_left_out_is_refused_when_found_when_placed_and_when_saved()
-> anyhow::Result<()> {
    let Some(world) = World::new().await? else {
        return Ok(());
    };
    let lessons = world.handle.lessons();
    first_turn_held_out_after_drafting(&world).await?;
    for mark in &LEFT_OUT {
        let find = world.worked(None).await?;
        let found = vec![find.clone()];
        assert_eq!(lessons.unread_worked_finds(found.clone()).await?, found);

        world.leave_out(mark, find.session_id).await?;
        let unread = lessons.unread_worked_finds(found).await?;
        assert_eq!(unread, Vec::new(), "{}", mark.name);
        let saved = draft_for(find)?;
        lessons.save_worked_draft(&saved).await?;
        refused_until_restored(&world, &saved, mark).await?;
    }
    world.db.cleanup().await
}
