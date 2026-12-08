use std::sync::Arc;

use arc_swap::ArcSwap;
use tokio::sync::Mutex;
use uuid::Uuid;

use crate::config::FilterWriteGuard;
use crate::filter::service::FilterService;
use crate::filter::{FilterConfig, FilterOutcome, FilterRule, apply_request_filter};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::proxy_repo::ProxyPersist as _;
use crate::store::persistence::test_support::{TestDbHandle, acquire_ephemeral_db, seed_project};

pub(super) const BODY: &[u8] =
    br#"{"system":[{"type":"text","text":"<scope-probe>x</scope-probe>"}]}"#;

pub(super) struct ScopeFixture {
    pub(super) db: TestDbHandle,
    pub(super) handle: PersistHandle,
    pub(super) omit: Uuid,
    pub(super) mac: Uuid,
    tag: String,
}

impl ScopeFixture {
    pub(super) async fn new() -> anyhow::Result<Self> {
        let db = acquire_ephemeral_db()
            .await?
            .ok_or_else(|| anyhow::anyhow!("MIKE_TEST_ADMIN_URL required"))?;
        let handle = PersistHandle::connect(&db.database_url).await?;
        let omit = Uuid::new_v4();
        let mac = Uuid::new_v4();
        crate::store::persistence::test_support::seed_machine(handle.pool(), omit).await?;
        crate::store::persistence::test_support::seed_machine(handle.pool(), mac).await?;
        handle.set_host_machine(omit);
        Ok(Self {
            db,
            handle,
            omit,
            mac,
            tag: Uuid::new_v4().simple().to_string(),
        })
    }

    pub(super) fn root(&self, rel: &str) -> String {
        format!("/srv/fr-{}/{rel}", self.tag)
    }

    pub(super) fn mac_root(&self, rel: &str) -> String {
        format!("/Users/fr-{}/{rel}", self.tag)
    }

    pub(super) async fn project(&self, rel: &str) -> anyhow::Result<i64> {
        seed_project(self.handle.pool(), &self.root(rel)).await
    }

    pub(super) async fn location(
        &self,
        machine: Uuid,
        project: i64,
        root: &str,
    ) -> anyhow::Result<Uuid> {
        Ok(sqlx::query_scalar(
            "INSERT INTO projects.locations(project_id, machine_uuid, root_path, replacement_done_at)
             VALUES ($1, $2, $3, now()) RETURNING location_uuid",
        )
        .bind(project)
        .bind(machine)
        .bind(root)
        .fetch_one(self.handle.pool())
        .await?)
    }

    pub(super) async fn legacy_rule(&self, path: Option<&str>) -> anyhow::Result<i64> {
        self.plain_insert(path, None).await
    }

    pub(super) async fn plain_insert(
        &self,
        path: Option<&str>,
        project_id: Option<i64>,
    ) -> anyhow::Result<i64> {
        Ok(sqlx::query_scalar(
            "INSERT INTO rules.rules
                 (uuid, kind_id, value, action_id, source_id, project_path, project_id)
             SELECT gen_random_uuid(), k.id, 'scope-probe', a.id, s.id, $1, $2
               FROM rules.kinds k, rules.actions a, rules.sources s
              WHERE k.code = 'xml_tag' AND a.code = 'drop' AND s.code = 'ui'
             RETURNING id",
        )
        .bind(path)
        .bind(project_id)
        .fetch_one(self.handle.pool())
        .await?)
    }

    pub(super) async fn rule_project(&self, rule: i64) -> anyhow::Result<Option<i64>> {
        Ok(
            sqlx::query_scalar("SELECT project_id FROM rules.rules WHERE id = $1")
                .bind(rule)
                .fetch_one(self.handle.pool())
                .await?,
        )
    }

    pub(super) async fn loaded(&self, rule: i64) -> anyhow::Result<FilterRule> {
        self.handle
            .proxy()
            .list_filter_rules()
            .await?
            .into_iter()
            .find(|r| r.id == rule)
            .ok_or_else(|| anyhow::anyhow!("rule {rule} not loaded"))
    }

    pub(super) async fn service(
        &self,
    ) -> anyhow::Result<(Arc<FilterService>, Arc<ArcSwap<FilterConfig>>)> {
        let config = Arc::new(ArcSwap::from_pointee(FilterConfig::default()));
        let lock = Arc::new(Mutex::new(FilterWriteGuard));
        let service =
            FilterService::reconcile_on_startup(config.clone(), lock, self.handle.clone()).await?;
        Ok((service, config))
    }
}

pub(super) fn fires(rule: &FilterRule, project_id: Option<i64>) -> bool {
    let cfg = FilterConfig {
        rules: vec![rule.clone()],
    };
    matches!(
        apply_request_filter(BODY, &cfg, project_id),
        FilterOutcome::Rewrote { .. }
    )
}
