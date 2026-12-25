use std::sync::Arc;

use sqlx::{Connection as _, PgConnection};
use tokio::sync::{Mutex, OnceCell};
use uuid::Uuid;

use crate::store::persistence::{PersistHandle, pool, pool_classes::PoolClasses};

use super::places::{AdminLogin, TEST_SERVER, connect_admin};
use super::provisioning::{
    RunKey, Template, create_database_at_version, create_database_from_template, drop_database,
    ensure_run_db, guard_against_capture_instance, guard_against_dev_db, mark_run_alive,
    prepare_template_db, run_db_name,
};
use super::sessions::{ensure_host_machine, ensure_test_machine};
use super::url::{replace_db_name, with_test_limits};

const DROP_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

static BOOTSTRAP: OnceCell<Option<Arc<TestDbContext>>> = OnceCell::const_new();

static RUN_DB_READY: OnceCell<String> = OnceCell::const_new();

#[derive(Debug)]
struct TestDbContext {
    admin_url: String,
    host: Uuid,
    template: Template,
    run: RunKey,
    place: AdminLogin,
}

impl TestDbContext {
    async fn open(admin_url: String) -> anyhow::Result<Self> {
        let mut admin = connect_admin(&admin_url).await?;
        guard_against_capture_instance(&mut admin).await?;
        let run = mark_run_alive(&mut admin, &run_db_name()).await?;
        TEST_SERVER.take(&mut admin).await?;
        let host = crate::machine_identity::load_default().await?.machine_uuid;
        let template = prepare_template_db(&mut admin, &admin_url, host).await?;
        Ok(Self {
            admin_url,
            host,
            template,
            run,
            place: Arc::new(Mutex::new(admin)),
        })
    }

    async fn seed_machines(&self, database_url: &str) -> anyhow::Result<()> {
        if self.template.holds_machines_of(self.host) {
            return Ok(());
        }
        let mut conn = PgConnection::connect(database_url).await?;
        ensure_host_machine(&mut conn, self.host).await?;
        ensure_test_machine(&mut conn).await?;
        conn.close().await?;
        Ok(())
    }
}

async fn login_or_connect(
    login: Option<AdminLogin>,
    admin_url: &str,
) -> anyhow::Result<AdminLogin> {
    match login {
        Some(login) => Ok(login),
        None => Ok(Arc::new(Mutex::new(connect_admin(admin_url).await?))),
    }
}

#[derive(Debug, Clone)]
pub struct TestDb {
    ctx: Arc<TestDbContext>,
    admin: Option<AdminLogin>,
}

impl TestDb {
    pub async fn bootstrap() -> anyhow::Result<Option<Self>> {
        let mut opened = None;
        let maybe_ctx = BOOTSTRAP
            .get_or_try_init(|| async {
                let admin_url = super::requirements::admin_url()?;
                guard_against_dev_db(&admin_url)?;
                let ctx = TestDbContext::open(admin_url).await?;
                opened = Some(Arc::clone(&ctx.place));
                anyhow::Ok(Some(Arc::new(ctx)))
            })
            .await?
            .clone();
        Ok(maybe_ctx.map(|ctx| Self { ctx, admin: opened }))
    }

    async fn admin(&self) -> anyhow::Result<AdminLogin> {
        login_or_connect(self.admin.clone(), &self.ctx.admin_url).await
    }

    fn handle(&self, db_name: String, kind: DbKind) -> anyhow::Result<TestDbHandle> {
        Ok(TestDbHandle {
            database_url: with_test_limits(&replace_db_name(&self.ctx.admin_url, &db_name)?),
            admin_url: self.ctx.admin_url.clone(),
            admin: None,
            db_name,
            cleaned_up: false,
            shared: kind == DbKind::Shared,
            schema: match kind {
                DbKind::Historical => TestSchema::Historical,
                DbKind::Shared | DbKind::Isolated => TestSchema::Current,
            },
        })
    }

    fn own_handle(&self, kind: DbKind) -> anyhow::Result<TestDbHandle> {
        self.handle(self.ctx.run.database_name(), kind)
    }

    pub async fn acquire_shared(&self) -> anyhow::Result<TestDbHandle> {
        let db_name = RUN_DB_READY
            .get_or_try_init(|| async {
                let name = run_db_name();
                let ctx = &self.ctx;
                let admin = self.admin().await?;
                ensure_run_db(&mut *admin.lock().await, &ctx.admin_url, ctx.host, &name).await?;
                ctx.seed_machines(&replace_db_name(&ctx.admin_url, &name)?)
                    .await?;
                anyhow::Ok(name)
            })
            .await?
            .clone();
        self.handle(db_name, DbKind::Shared)
    }

    pub async fn acquire(&self) -> anyhow::Result<TestDbHandle> {
        self.acquire_shared().await
    }

    pub async fn acquire_isolated(&self) -> anyhow::Result<TestDbHandle> {
        let mut handle = self.own_handle(DbKind::Isolated)?;
        let ctx = &self.ctx;
        let admin = self.admin().await?;
        create_database_from_template(
            &mut *admin.lock().await,
            &ctx.admin_url,
            ctx.host,
            &handle.db_name,
        )
        .await?;
        handle.admin = Some(admin);
        ctx.seed_machines(&handle.database_url).await?;
        Ok(handle)
    }

    pub async fn acquire_at_version(&self, version: i64) -> anyhow::Result<TestDbHandle> {
        let mut handle = self.own_handle(DbKind::Historical)?;
        let admin = self.admin().await?;
        create_database_at_version(
            &mut *admin.lock().await,
            &handle.admin_url,
            &handle.db_name,
            version,
        )
        .await?;
        handle.admin = Some(admin);
        let mut conn = PgConnection::connect(&handle.database_url).await?;
        ensure_host_machine(&mut conn, self.ctx.host).await?;
        conn.close().await?;
        Ok(handle)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DbKind {
    Shared,
    Isolated,
    Historical,
}

pub async fn acquire_ephemeral_db() -> anyhow::Result<Option<TestDbHandle>> {
    let Some(test_db) = TestDb::bootstrap().await? else {
        return Ok(None);
    };
    test_db.acquire_isolated().await.map(Some)
}

pub struct TestDbHandle {
    pub database_url: String,
    admin_url: String,
    admin: Option<AdminLogin>,
    db_name: String,
    cleaned_up: bool,
    shared: bool,
    schema: TestSchema,
}

enum TestSchema {
    Current,
    Historical,
}

pub const TEST_HOST_MACHINE: Uuid = Uuid::from_u128(0x0000_0000_0000_4630_8000_0000_0000_0630);

impl TestDbHandle {
    pub async fn persist(
        &self,
    ) -> Result<crate::store::persistence::PersistHandle, crate::store::persistence::PersistError>
    {
        match self.schema {
            TestSchema::Current => {
                let pool = pool::build_pool(&self.database_url).await?;
                let handle = PersistHandle::from_pools(PoolClasses::single(pool));
                handle.set_host_machine(TEST_HOST_MACHINE);
                Ok(handle)
            }
            TestSchema::Historical => {
                join_test_machine(PersistHandle::connect(&self.database_url).await?).await
            }
        }
    }

    pub fn url_with_production_limits(&self) -> anyhow::Result<String> {
        replace_db_name(&self.admin_url, &self.db_name)
    }

    pub async fn cleanup(mut self) -> anyhow::Result<()> {
        if self.cleaned_up || self.shared {
            return Ok(());
        }
        let admin = login_or_connect(self.admin.take(), &self.admin_url).await?;
        drop_database(&mut *admin.lock().await, &self.db_name).await?;
        self.cleaned_up = true;
        Ok(())
    }
}

pub async fn join_test_machine(
    handle: crate::store::persistence::PersistHandle,
) -> Result<crate::store::persistence::PersistHandle, crate::store::persistence::PersistError> {
    let mut conn = handle.pool().acquire().await?;
    ensure_test_machine(&mut conn).await?;
    drop(conn);
    handle.set_host_machine(TEST_HOST_MACHINE);
    Ok(handle)
}

impl std::fmt::Debug for TestDbHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TestDbHandle")
            .field("db_name", &self.db_name)
            .field("cleaned_up", &self.cleaned_up)
            .finish()
    }
}

impl Drop for TestDbHandle {
    fn drop(&mut self) {
        if self.cleaned_up || self.shared {
            return;
        }
        let admin_url = self.admin_url.clone();
        let db_name = self.db_name.clone();

        let join = std::thread::spawn(move || run_cleanup_drop(admin_url, db_name));
        let _ = join.join();
    }
}

fn build_cleanup_runtime(db_name: &str) -> Option<tokio::runtime::Runtime> {
    match tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
    {
        Ok(rt) => Some(rt),
        Err(e) => {
            tracing::warn!(
                db = %db_name,
                error = %e,
                "TestDbHandle::Drop: failed to build cleanup runtime"
            );
            None
        }
    }
}

fn run_cleanup_drop(admin_url: String, db_name: String) {
    let Some(rt) = build_cleanup_runtime(&db_name) else {
        return;
    };
    match rt.block_on(drop_within(DROP_WAIT, &admin_url, &db_name)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => log_drop_failed(&db_name, &e),
        Err(_) => log_drop_left_to_server(&db_name),
    }
}

async fn drop_within(
    wait: std::time::Duration,
    admin_url: &str,
    db_name: &str,
) -> Result<anyhow::Result<()>, tokio::time::error::Elapsed> {
    tokio::time::timeout(wait, async {
        let mut admin = PgConnection::connect(admin_url).await?;
        drop_database(&mut admin, db_name).await
    })
    .await
}

fn log_drop_failed(db_name: &str, e: &anyhow::Error) {
    tracing::warn!(
        db = %db_name,
        error = %e,
        "TestDbHandle::Drop cleanup failed; ephemeral DB may be orphaned"
    );
}

fn log_drop_left_to_server(db_name: &str) {
    tracing::debug!(
        db = %db_name,
        "TestDbHandle::Drop stopped waiting; the server finishes the drop once this process closes its logins"
    );
}

#[cfg(test)]
#[path = "handle_tests.rs"]
mod tests;
