use super::{
    Jobs, SLOTS, Watches, Worker, execute,
    scan_test_support::{durable_tempdir, executor, write},
};
use crate::scoped_work::Executor;
use crate::store::persistence::{
    PersistHandle, knowledge_work as work, test_support::seed_machine,
};
use notify::{Event, EventKind};
use std::path::{Path, PathBuf};
use uuid::Uuid;

pub(super) async fn load(db: &PersistHandle, project: i64, home: &Path) -> anyhow::Result<()> {
    let machine = seed_machine(db.pool(), Uuid::new_v4()).await?;
    let roots = durable_tempdir()?;
    let mut start = 0;
    for size in [10, 100] {
        let mut paths = Vec::new();
        for n in start..=size {
            let root = roots.path().join(n.to_string());
            write(&root.join("AGENTS.md"), "initial instructions")?;
            paths.push(root.to_string_lossy().into_owned());
        }
        sqlx::query(
            "INSERT INTO projects.locations(machine_uuid,project_id,root_path)
            SELECT $1,$2,path FROM unnest($3::text[]) AS t(path)",
        )
        .bind(machine)
        .bind(project)
        .bind(paths)
        .execute(db.pool())
        .await?;
        let boot = executor(db, machine).await?;
        drain(db, home, boot, false).await?;
        let path = roots.path().join("0");
        exercise(db, home, boot, &path, size).await?;
        start = size + 1;
    }
    unchanged_files_stay_unread(db, project, home).await
}

fn worker(db: &PersistHandle, home: &Path, recovering: bool) -> Worker {
    Worker {
        db: db.clone(),
        home: home.to_owned(),
        watches: Watches::new(),
        recovering,
        started: true,
        pending: None,
    }
}

async fn batch(worker: &mut Worker, boot: Executor) -> anyhow::Result<usize> {
    let mut jobs = Jobs::new();
    worker.fill(&mut jobs, boot).await?;
    let launched = jobs.len();
    assert!(launched <= SLOTS);
    while let Some(result) = jobs.join_next().await {
        assert_eq!(result??.failed, 0);
    }
    worker.watches.check_limits()?;
    Ok(launched)
}

async fn drain(
    db: &PersistHandle,
    home: &Path,
    boot: Executor,
    recovering: bool,
) -> anyhow::Result<usize> {
    let mut worker = worker(db, home, recovering);
    let mut total = 0;
    loop {
        let n = batch(&mut worker, boot).await?;
        total += n;
        anyhow::ensure!(total <= 512, "work did not drain");
        if n == 0 && !worker.recovering {
            break;
        }
    }
    assert_eq!(worker.watches.check_limits()?, total);
    Ok(total)
}

async fn exercise(
    db: &PersistHandle,
    home: &Path,
    boot: Executor,
    root: &Path,
    size: i64,
) -> anyhow::Result<()> {
    let id: i64 = sqlx::query_scalar(
        "SELECT w.id FROM state.knowledge_work w
        JOIN projects.locations l USING(location_uuid)
        WHERE w.machine_uuid=$1 AND w.purpose='collect' AND l.root_path=$2",
    )
    .bind(boot.machine)
    .bind(root.to_string_lossy().as_ref())
    .fetch_one(db.pool())
    .await?;
    let file = root.join("AGENTS.md");
    let before = stats(db, boot.machine).await?;
    let active = format!("active {size:03}");
    write(&file, &active)?;
    work::enqueue(
        db,
        boot.machine,
        serde_json::json!([{"id":id,"reason":"filesystem","paths":[file]}]),
    )
    .await?;
    assert_eq!(drain(db, home, boot, false).await?, 1);
    let indexed = stats(db, boot.machine).await?;
    indexed.one_edit(&before, active.len(), 0);
    recover_edit(db, home, boot.machine, id, &file, size).await
}

async fn recover_edit(
    db: &PersistHandle,
    home: &Path,
    machine: Uuid,
    id: i64,
    file: &Path,
    size: i64,
) -> anyhow::Result<()> {
    let indexed = stats(db, machine).await?;
    let missed = format!("missed {size:03}");
    write(file, &missed)?;
    interrupt(db, home, machine, id).await?;
    let partial = stats(db, machine).await?;
    assert_eq!(partial.revisions, indexed.revisions + 1);
    let resumed = executor(db, machine).await?;
    let expected = 3 * (size + 1) + 1;
    assert_eq!(drain(db, home, resumed, true).await? as i64, expected);
    let after = stats(db, machine).await?;
    after.one_edit(&indexed, missed.len(), missed.len());
    assert_eq!(after.files - partial.files, 2 * (size + 1));
    verify_drained(db, resumed, expected, id, &missed).await
}

async fn interrupt(db: &PersistHandle, home: &Path, machine: Uuid, id: i64) -> anyhow::Result<()> {
    sqlx::query(
        "UPDATE state.knowledge_work SET verified_at=now()-interval '1 day',
            due_at=now()-interval '1 second' WHERE id=$1",
    )
    .bind(id)
    .execute(db.pool())
    .await?;
    let boot = executor(db, machine).await?;
    work::resume(db, boot).await?;
    let pending: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM state.knowledge_work
        WHERE machine_uuid=$1 AND pending>processed",
    )
    .bind(machine)
    .fetch_one(db.pool())
    .await?;
    assert_eq!(pending, 32);
    assert_eq!(batch(&mut worker(db, home, false), boot).await?, SLOTS);
    sqlx::query("UPDATE state.boots SET stopped_at=now() WHERE id=$1")
        .bind(boot.boot_id)
        .execute(db.pool())
        .await?;
    Ok(())
}

#[derive(sqlx::FromRow, Debug, Default, PartialEq)]
struct Stats {
    revisions: i64,
    updates: i64,
    body: i64,
    checkout: i64,
    unchanged: i64,
    files: i64,
}

impl Stats {
    fn since(&self, prior: &Self) -> Self {
        Self {
            revisions: self.revisions - prior.revisions,
            updates: self.updates - prior.updates,
            body: self.body - prior.body,
            checkout: self.checkout - prior.checkout,
            unchanged: self.unchanged - prior.unchanged,
            files: self.files - prior.files,
        }
    }

    fn one_edit(&self, prior: &Self, len: usize, checkout: usize) {
        assert_eq!(self.revisions - prior.revisions, 1);
        assert_eq!(self.updates - prior.updates, 1);
        assert_eq!(self.body - prior.body, len as i64);
        assert_eq!(self.checkout - prior.checkout, checkout as i64);
        assert_eq!(self.unchanged, prior.unchanged);
    }
}

async fn stats(db: &PersistHandle, machine: Uuid) -> anyhow::Result<Stats> {
    Ok(sqlx::query_as(
        "SELECT
        (SELECT count(*) FROM memory.knowledge_revisions r
         JOIN memory.knowledge_documents d USING(document_uuid)
         JOIN state.knowledge_work j USING(source_uuid) WHERE j.machine_uuid=$1) AS revisions,
        sum(updates) FILTER(WHERE purpose='collect')::bigint AS updates,
        sum(body_bytes) FILTER(WHERE purpose='collect')::bigint AS body,
        sum(body_bytes) FILTER(WHERE purpose='checkout')::bigint AS checkout,
        sum(unchanged_bytes)::bigint AS unchanged, sum(files_checked)::bigint AS files
        FROM state.knowledge_work WHERE machine_uuid=$1",
    )
    .bind(machine)
    .fetch_one(db.pool())
    .await?)
}

async fn verify_drained(
    db: &PersistHandle,
    boot: Executor,
    expected: i64,
    id: i64,
    body: &str,
) -> anyhow::Result<()> {
    let done: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM state.knowledge_work
        WHERE machine_uuid=$1 AND boot_id=$2 AND pending=processed AND expires_at IS NULL
        AND last_error IS NULL AND verified_at IS NOT NULL AND due_at>now()",
    )
    .bind(boot.machine)
    .bind(boot.boot_id)
    .fetch_one(db.pool())
    .await?;
    assert_eq!(done, expected);
    assert!(work::claim(db, boot, 1).await?.is_empty());
    let current: String = sqlx::query_scalar(
        "SELECT r.body FROM state.knowledge_work w
        JOIN memory.knowledge_documents d USING(source_uuid)
        JOIN memory.knowledge_revisions r ON d.current_revision=r.id
        WHERE w.id=$1 AND d.deleted_at IS NULL",
    )
    .bind(id)
    .fetch_one(db.pool())
    .await?;
    assert_eq!(current, body);
    Ok(())
}

const AGENTS: &str = "agents of the first location";
const CLAUDE: &str = "claude instructions, longer than the agents file beside it";
const ROWS: usize = 7;
const FILES: i64 = 6;

struct Pair<'a> {
    db: &'a PersistHandle,
    home: &'a Path,
    boot: Executor,
    watches: Watches,
    first: PathBuf,
    second: PathBuf,
}

async fn unchanged_files_stay_unread(
    db: &PersistHandle,
    project: i64,
    home: &Path,
) -> anyhow::Result<()> {
    let machine = seed_machine(db.pool(), Uuid::new_v4()).await?;
    let roots = durable_tempdir()?;
    let (first, second) = (roots.path().join("a"), roots.path().join("b"));
    write(&first.join("AGENTS.md"), AGENTS)?;
    write(&first.join("CLAUDE.md"), CLAUDE)?;
    write(&second.join("AGENTS.md"), "second location")?;
    sqlx::query(
        "INSERT INTO projects.locations(machine_uuid,project_id,root_path)
        SELECT $1,$2,path FROM unnest($3::text[]) AS t(path)",
    )
    .bind(machine)
    .bind(project)
    .bind([&first, &second].map(|p| p.to_string_lossy().into_owned()))
    .execute(db.pool())
    .await?;
    let boot = executor(db, machine).await?;
    let mut pair = Pair {
        db,
        home,
        boot,
        watches: Watches::new(),
        first,
        second,
    };
    assert_eq!(pair.run_due().await?, ROWS);
    pair.overflow_reads_only_the_named_file().await?;
    pair.overflow_reads_only_a_changed_file().await?;
    let ids = pair.schedule_first_location().await?;
    pair.crossing_the_deadline_leaves_the_audit_due(&ids)
        .await?;
    pair.audit_reads_both_files_and_moves_the_deadline(&ids)
        .await
}

impl Pair<'_> {
    async fn run_due(&mut self) -> anyhow::Result<usize> {
        let mut total = 0;
        loop {
            let jobs = work::claim(self.db, self.boot, 16).await?;
            if jobs.is_empty() {
                return Ok(total);
            }
            total += jobs.len();
            self.run(jobs).await?;
        }
    }

    async fn run(&mut self, jobs: Vec<work::Claim>) -> anyhow::Result<()> {
        for job in &jobs {
            drop(self.watches.prepare(job, self.home));
        }
        let runs = jobs.iter().map(|job| execute::run(self.db, self.home, job));
        for out in futures::future::try_join_all(runs).await? {
            assert_eq!(out.failed, 0);
        }
        Ok(())
    }

    async fn stats(&self) -> anyhow::Result<Stats> {
        stats(self.db, self.boot.machine).await
    }

    async fn hint(&mut self, named: Option<&Path>) -> anyhow::Result<()> {
        let event = named.map(|path| Event::new(EventKind::Any).add_path(path.to_owned()));
        let hints = self.watches.hints(event);
        work::enqueue(self.db, self.boot.machine, hints).await?;
        Ok(())
    }

    async fn overflow_reads_only_the_named_file(&mut self) -> anyhow::Result<()> {
        let named = self.first.join("AGENTS.md");
        let read = AGENTS.len() as i64;
        for arrives_with_overflow in [true, false] {
            let before = self.stats().await?;
            self.watches.set_overflow();
            if arrives_with_overflow {
                self.hint(Some(&named)).await?;
            } else {
                self.hint(None).await?;
                self.hint(Some(&named)).await?;
            }
            assert_eq!(self.run_due().await?, ROWS);
            assert_eq!(
                self.stats().await?.since(&before),
                Stats {
                    body: read,
                    checkout: read,
                    unchanged: read,
                    files: FILES,
                    ..Stats::default()
                },
                "named file arrives with the overflow: {arrives_with_overflow}"
            );
        }
        Ok(())
    }

    async fn overflow_reads_only_a_changed_file(&mut self) -> anyhow::Result<()> {
        let before = self.stats().await?;
        self.watches.set_overflow();
        self.hint(None).await?;
        assert_eq!(self.run_due().await?, ROWS);
        let idle = self.stats().await?;
        assert_eq!(
            idle.since(&before),
            Stats {
                files: FILES,
                ..Stats::default()
            }
        );
        let body = "second location, rewritten without an event";
        write(&self.second.join("AGENTS.md"), body)?;
        self.watches.set_overflow();
        self.hint(None).await?;
        assert_eq!(self.run_due().await?, ROWS);
        assert_eq!(
            self.stats().await?.since(&idle),
            Stats {
                revisions: 1,
                updates: 1,
                body: body.len() as i64,
                checkout: body.len() as i64,
                files: FILES,
                ..Stats::default()
            }
        );
        Ok(())
    }

    async fn crossing_the_deadline_leaves_the_audit_due(
        &mut self,
        ids: &[i64],
    ) -> anyhow::Result<()> {
        let ordinary = work::claim(self.db, self.boot, 16).await?;
        assert_eq!(ordinary.len(), ids.len());
        assert!(ordinary.iter().all(|job| !job.audit));
        sqlx::query(
            "UPDATE state.knowledge_work SET audit_at='2026-01-01 00:00:00+00' WHERE id=ANY($1)",
        )
        .bind(ids)
        .execute(self.db.pool())
        .await?;
        let before = self.stats().await?;
        self.run(ordinary).await?;
        assert_eq!(
            self.stats().await?.since(&before),
            Stats {
                files: 4,
                ..Stats::default()
            }
        );
        assert_eq!(
            self.count_rows(
                ids,
                "SELECT count(*) FROM state.knowledge_work WHERE id=ANY($1) AND expires_at IS NULL
                 AND audit_at='2026-01-01 00:00:00+00' AND due_at<=now()"
            )
            .await?,
            2
        );
        Ok(())
    }

    async fn audit_reads_both_files_and_moves_the_deadline(
        &mut self,
        ids: &[i64],
    ) -> anyhow::Result<()> {
        let before = self.stats().await?;
        let audits = work::claim(self.db, self.boot, 16).await?;
        assert_eq!(audits.len(), ids.len());
        assert!(audits.iter().all(|job| job.audit));
        self.run(audits).await?;
        let read = (AGENTS.len() + CLAUDE.len()) as i64;
        assert_eq!(
            self.stats().await?.since(&before),
            Stats {
                body: read,
                checkout: read,
                unchanged: read,
                files: 4,
                ..Stats::default()
            }
        );
        assert_eq!(
            self.count_rows(
                ids,
                "SELECT count(*) FROM state.knowledge_work WHERE id=ANY($1)
                 AND audit_at BETWEEN now()+interval '23 hours 59 minutes' AND now()+interval '24 hours'
                 AND due_at>now() AND due_at<=now()+interval '15 minutes'"
            )
            .await?,
            2
        );
        Ok(())
    }

    async fn schedule_first_location(&self) -> anyhow::Result<Vec<i64>> {
        let ids: Vec<i64> = sqlx::query_scalar(
            "UPDATE state.knowledge_work w SET audit_at=now()+interval '1 hour', due_at=now()
            FROM projects.locations l WHERE l.location_uuid=w.location_uuid
            AND w.machine_uuid=$1 AND l.root_path=$2 AND w.purpose IN ('checkout','collect')
            RETURNING w.id",
        )
        .bind(self.boot.machine)
        .bind(self.first.to_string_lossy().as_ref())
        .fetch_all(self.db.pool())
        .await?;
        assert_eq!(ids.len(), 2);
        Ok(ids)
    }

    async fn count_rows(&self, ids: &[i64], query: &'static str) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(query)
            .bind(ids)
            .fetch_one(self.db.pool())
            .await?)
    }
}
