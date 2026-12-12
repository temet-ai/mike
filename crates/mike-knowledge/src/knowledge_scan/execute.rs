use super::{
    declared, delta, machine,
    sync::{Spec, builtin_specs},
};
use crate::location_work::Subject;
use crate::store::persistence::knowledge_work::{Claim, Cost};
use crate::store::persistence::project_knowledge::SourceOwner;
use crate::store::persistence::{PersistError, PersistHandle};
use crate::workspace::checkout_watch::facts;
use std::path::{Path, PathBuf};

#[derive(Default, Debug)]
pub(super) struct Outcome {
    pub scanned: usize,
    pub updated: usize,
    pub failed: usize,
    pub bytes: i64,
}

pub(super) async fn run(
    db: &PersistHandle,
    home: &Path,
    job: &Claim,
) -> Result<Outcome, PersistError> {
    let result = match job.subject() {
        Subject::Machine(_) | Subject::Catalog(_) => catalog(db, home, job).await,
        Subject::Checkout(location) => checkout(db, job, location).await,
        Subject::Source(id) => source(db, job, id).await,
    };
    match result {
        Ok(report) => Ok(report),
        Err(error) => {
            tracing::warn!(work=job.id,%error,"knowledge work deferred");
            job.defer(db, &error.to_string()).await?;
            Ok(Outcome {
                failed: 1,
                ..Outcome::default()
            })
        }
    }
}

async fn checkout(
    db: &PersistHandle,
    job: &Claim,
    location: uuid::Uuid,
) -> anyhow::Result<Outcome> {
    let dirty = if job.audit {
        vec!["*".into()]
    } else {
        job.dirty.clone()
    };
    let facts = facts::inspect(
        db,
        job.machine_uuid,
        location,
        serde_json::from_value(job.checkout_cache.clone())?,
        dirty,
    )
    .await?;
    let changed = commit_checkout(db, job, &facts).await?;
    tracing::debug!(%location, changed, bytes=facts.bytes, "checkout facts recorded");
    Ok(Outcome::default())
}

async fn commit_checkout(
    db: &PersistHandle,
    job: &Claim,
    facts: &facts::Facts,
) -> anyhow::Result<bool> {
    let mut tx = db.pool().begin().await?;
    job.lock(&mut tx).await?;
    sqlx::query("UPDATE state.knowledge_work SET checkout_cache=$2 WHERE id=$1 AND checkout_cache IS DISTINCT FROM $2")
        .bind(job.id).bind(serde_json::to_value(&facts.cache)?).execute(&mut *tx).await?;
    job.finish(
        &mut tx,
        Cost {
            bytes: facts.bytes,
            files: facts.cache.len() as i64,
            ..Cost::default()
        },
    )
    .await?;
    let changed = facts.write(&mut tx, job.machine_uuid).await?;
    if changed {
        sqlx::query("UPDATE state.knowledge_work SET updates=updates+1 WHERE id=$1")
            .bind(job.id)
            .execute(&mut *tx)
            .await?;
    }
    tx.commit().await?;
    Ok(changed)
}

async fn catalog(db: &PersistHandle, home: &Path, job: &Claim) -> anyhow::Result<Outcome> {
    let mut error = None;
    let mut specs = if let Some(root) = &job.checkout {
        let mut specs = builtin_specs(root, home);
        let declarations = declared::read(root).await;
        match (declarations, tokio::fs::read_dir(root).await) {
            (Ok(found), Ok(_)) => specs.extend(found.into_iter().map(Spec::from)),
            (Err(e), _) => error = Some(e.to_string()),
            (_, Err(e)) => error = Some(e.to_string()),
        }
        specs
    } else {
        anyhow::ensure!(job.location_uuid.is_none(), "location owner changed");
        machine::machine_specs(home).into()
    };
    let mut present = Vec::new();
    for spec in specs.drain(..) {
        if spec.declared
            || tokio::fs::metadata(&spec.root)
                .await
                .is_ok_and(|m| m.is_dir())
        {
            present.push(spec);
        }
    }
    job.publish_catalog(db, &present, error.as_deref()).await?;
    Ok(Outcome {
        failed: usize::from(error.is_some()),
        ..Outcome::default()
    })
}

pub(super) fn root_conflict(owner: SourceOwner, stored: Option<&str>) -> String {
    let detail = stored.map_or_else(
        || "has no stored row that could be read".to_owned(),
        |p| format!("stores it at {p}"),
    );
    format!("the source name already refers to a different root: {owner} {detail}")
}

impl Claim {
    pub(super) fn spec(&self) -> anyhow::Result<Spec> {
        let value = self
            .specification
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("missing source specification"))?;
        let owner = self.location_uuid.map_or(
            SourceOwner::Machine(self.machine_uuid),
            SourceOwner::Location,
        );
        let root = self
            .effective_root
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!(root_conflict(owner, None)))?;
        Ok(Spec {
            name: value["name"].as_str().unwrap_or_default().to_owned(),
            kind: serde_json::from_value(value["kind"].clone())?,
            root: PathBuf::from(root),
            scope: serde_json::from_value(value["scope"].clone())?,
            declared: value["declared"] == true,
        })
    }
}

async fn source(db: &PersistHandle, job: &Claim, id: uuid::Uuid) -> anyhow::Result<Outcome> {
    let spec = job.spec()?;
    if let Err(e) = tokio::fs::read_dir(&spec.root).await {
        let message = format!(
            "the source root {} does not exist or is inaccessible: {e}",
            spec.root.display()
        );
        let repeated = job.last_failure.as_ref() == Some(&message)
            && job.generation == job.last_failure_generation;
        job.defer(db, &message).await?;
        return Ok(Outcome {
            failed: usize::from(!repeated),
            ..Outcome::default()
        });
    }
    let previous = job.manifest(db).await?;
    let dirty = job.dirty.clone();
    let audit = job.audit;
    let delta = tokio::task::spawn_blocking(move || delta::collect(&spec, previous, &dirty, audit))
        .await??;
    let cost = job.publish(db, id, delta).await?;
    tracing::debug!(source=%id,reason=%job.reason,files=cost.files,bytes=cost.bytes,
        unchanged_bytes=cost.unchanged,changed=cost.changed,"knowledge source verified");
    Ok(Outcome {
        scanned: 1,
        updated: usize::from(cost.changed),
        bytes: cost.bytes,
        ..Outcome::default()
    })
}
