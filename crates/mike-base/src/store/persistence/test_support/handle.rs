use std::sync::{Arc, Mutex, PoisonError};

use sqlx::{Connection as _, PgConnection, PgPool};
use tokio::sync::OnceCell;
use uuid::Uuid;

use crate::store::persistence::{PersistHandle, pool, pool_classes::PoolClasses};

use super::provisioning::{
    TEST_DB_PREFIX, Template, create_database_at_version, create_private_db, drop_database,
    ensure_run_db, guard_against_capture_instance, guard_against_dev_db, prepare_template_db,
    run_db_name, template_db_name,
};
use super::recycling::leave_spare;
use super::sessions::{ensure_host_machine, ensure_test_machine};
use super::url::replace_db_name;

const DROP_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

static BOOTSTRAP: OnceCell<Option<Arc<TestDbContext>>> = OnceCell::const_new();

static RUN_DB_READY: OnceCell<String> = OnceCell::const_new();

#[derive(Debug)]
struct TestDbContext {
    admin_url: String,
    host: Uuid,
    template: Template,
}

impl TestDbContext {
    async fn open(admin: &mut PgConnection, admin_url: String) -> anyhow::Result<Self> {
        guard_against_capture_instance(admin).await?;
        let host = crate::machine_identity::load_default().await?.machine_uuid;
        let template = prepare_template_db(admin, &admin_url, host).await?;
        Ok(Self {
            admin_url,
            host,
            template,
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

#[derive(Debug, Default)]
struct AdminConnection(Mutex<Option<PgConnection>>);

impl AdminConnection {
    fn holding(conn: Option<PgConnection>) -> Self {
        Self(Mutex::new(conn))
    }

    async fn take_or_connect(&self, admin_url: &str) -> anyhow::Result<PgConnection> {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        match held {
            Some(conn) => Ok(conn),
            None => Ok(PgConnection::connect(admin_url).await?),
        }
    }
}

#[derive(Debug, Default)]
struct OpenedPool(Mutex<Option<(tokio::runtime::Id, PgPool)>>);

impl OpenedPool {
    fn holding(pool: Option<PgPool>) -> Self {
        let runtime = tokio::runtime::Handle::current().id();
        Self(Mutex::new(pool.map(|pool| (runtime, pool))))
    }

    fn take(&self) -> Option<PgPool> {
        let held = self.0.lock().unwrap_or_else(PoisonError::into_inner).take();
        let runtime = tokio::runtime::Handle::current().id();
        held.filter(|(opened_on, _)| *opened_on == runtime)
            .map(|(_, pool)| pool)
    }
}

#[derive(Debug, Clone)]
pub struct TestDb {
    ctx: Arc<TestDbContext>,
    admin: Arc<AdminConnection>,
}

impl TestDb {
    pub async fn bootstrap() -> anyhow::Result<Option<Self>> {
        let mut opened = None;
        let maybe_ctx = BOOTSTRAP
            .get_or_try_init(|| async {
                let admin_url = super::requirements::admin_url()?;
                guard_against_dev_db(&admin_url)?;
                let mut admin = PgConnection::connect(&admin_url).await?;
                let ctx = TestDbContext::open(&mut admin, admin_url).await?;
                opened = Some(admin);
                anyhow::Ok(Some(Arc::new(ctx)))
            })
            .await?
            .clone();
        let admin = Arc::new(AdminConnection::holding(opened));
        Ok(maybe_ctx.map(|ctx| Self { ctx, admin }))
    }

    async fn admin(&self) -> anyhow::Result<PgConnection> {
        self.admin.take_or_connect(&self.ctx.admin_url).await
    }

    fn handle(&self, db_name: String, kind: DbKind) -> anyhow::Result<TestDbHandle> {
        Ok(TestDbHandle {
            database_url: replace_db_name(&self.ctx.admin_url, &db_name)?,
            admin_url: self.ctx.admin_url.clone(),
            admin: AdminConnection::default(),
            opened: OpenedPool::default(),
            db_name,
            cleaned_up: false,
            shared: kind == DbKind::Shared,
            schema: match kind {
                DbKind::Historical => TestSchema::Historical,
                DbKind::Shared | DbKind::Isolated => TestSchema::Current,
            },
        })
    }

    pub async fn acquire_shared(&self) -> anyhow::Result<TestDbHandle> {
        let db_name = RUN_DB_READY
            .get_or_try_init(|| async {
                let name = run_db_name();
                let ctx = &self.ctx;
                let mut admin = self.admin().await?;
                ensure_run_db(&mut admin, &ctx.admin_url, ctx.host, &name).await?;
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
        let mut handle = self.handle(ephemeral_name(), DbKind::Isolated)?;
        let ctx = &self.ctx;
        let mut admin = self.admin().await?;
        let opened =
            create_private_db(&mut admin, &ctx.admin_url, ctx.host, &handle.db_name).await?;
        handle.admin = AdminConnection::holding(Some(admin));
        handle.opened = OpenedPool::holding(opened);
        ctx.seed_machines(&handle.database_url).await?;
        Ok(handle)
    }

    pub async fn acquire_at_version(&self, version: i64) -> anyhow::Result<TestDbHandle> {
        let mut handle = self.handle(ephemeral_name(), DbKind::Historical)?;
        let mut admin = self.admin().await?;
        create_database_at_version(&mut admin, &handle.admin_url, &handle.db_name, version).await?;
        handle.admin = AdminConnection::holding(Some(admin));
        let mut conn = PgConnection::connect(&handle.database_url).await?;
        ensure_host_machine(&mut conn, self.ctx.host).await?;
        conn.close().await?;
        Ok(handle)
    }
}

fn ephemeral_name() -> String {
    format!("{TEST_DB_PREFIX}{}", Uuid::new_v4().simple())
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
    admin: AdminConnection,
    opened: OpenedPool,
    db_name: String,
    cleaned_up: bool,
    shared: bool,
    schema: TestSchema,
}

#[derive(Debug, Clone, Copy)]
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
                let pool = match self.opened.take() {
                    Some(pool) => pool,
                    None => pool::build_pool(&self.database_url).await?,
                };
                let handle = PersistHandle::from_pools(PoolClasses::single(pool));
                handle.set_host_machine(TEST_HOST_MACHINE);
                Ok(handle)
            }
            TestSchema::Historical => {
                join_test_machine(PersistHandle::connect(&self.database_url).await?).await
            }
        }
    }

    pub async fn cleanup(mut self) -> anyhow::Result<()> {
        if self.cleaned_up || self.shared {
            return Ok(());
        }
        let mut admin = self.admin.take_or_connect(&self.admin_url).await?;
        release(&mut admin, &self.db_name, self.schema).await?;
        self.cleaned_up = true;
        Ok(())
    }
}

async fn release(
    admin: &mut PgConnection,
    db_name: &str,
    schema: TestSchema,
) -> anyhow::Result<()> {
    match schema {
        TestSchema::Current => leave_spare(admin, template_db_name()?, db_name).await,
        TestSchema::Historical => drop_database(admin, db_name).await,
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
        let schema = self.schema;

        let join = std::thread::spawn(move || run_cleanup_drop(admin_url, db_name, schema));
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

fn run_cleanup_drop(admin_url: String, db_name: String, schema: TestSchema) {
    let Some(rt) = build_cleanup_runtime(&db_name) else {
        return;
    };
    match rt.block_on(release_within(DROP_WAIT, &admin_url, &db_name, schema)) {
        Ok(Ok(())) => {}
        Ok(Err(e)) => log_drop_failed(&db_name, &e),
        Err(_) => log_drop_left_to_server(&db_name),
    }
}

async fn release_within(
    wait: std::time::Duration,
    admin_url: &str,
    db_name: &str,
    schema: TestSchema,
) -> Result<anyhow::Result<()>, tokio::time::error::Elapsed> {
    tokio::time::timeout(wait, async {
        let mut admin = PgConnection::connect(admin_url).await?;
        release(&mut admin, db_name, schema).await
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
