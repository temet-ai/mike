use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use arc_swap::ArcSwapOption;
use sqlx::types::Json;
use tokio::sync::watch;
use uuid::Uuid;

use super::{Capabilities, CapabilityRow, CapabilityState, MachineNow};
use crate::store::persistence::{PersistError, PersistHandle};

fn epoch() -> Instant {
    static EPOCH: OnceLock<Instant> = OnceLock::new();
    *EPOCH.get_or_init(Instant::now)
}

const CLOCK_ORIGIN_MS: u64 = 24 * 60 * 60 * 1000;

fn millis_since_epoch(at: Instant) -> u64 {
    u64::try_from(at.saturating_duration_since(epoch()).as_millis())
        .unwrap_or(u64::MAX)
        .saturating_add(CLOCK_ORIGIN_MS)
}

#[derive(Default)]
struct LastBeat(AtomicU64);

#[derive(Default)]
struct CapabilitiesMemo(ArcSwapOption<Capabilities>);

struct CapabilitiesVersion(watch::Sender<u64>);

impl Default for CapabilitiesVersion {
    fn default() -> Self {
        Self(watch::Sender::new(0))
    }
}

pub(super) async fn upsert_capabilities(
    connection: &mut sqlx::PgConnection,
    machine_uuid: Uuid,
    capabilities: &[String],
    oks: &[bool],
    details: &[Option<String>],
) -> Result<(), PersistError> {
    sqlx::query!(
        "INSERT INTO projects.machine_capabilities AS cap
                (machine_uuid, capability, ok, detail, checked_at, since)
         SELECT $1, row.capability, row.ok, row.detail, now(), now()
           FROM unnest($2::text[], $3::bool[], $4::text[]) AS row(capability, ok, detail)
         ON CONFLICT (machine_uuid, capability) DO UPDATE
            SET ok = EXCLUDED.ok,
                detail = EXCLUDED.detail,
                checked_at = now(),
                since = CASE WHEN cap.ok IS DISTINCT FROM EXCLUDED.ok THEN now() ELSE cap.since END",
        machine_uuid,
        capabilities,
        oks,
        details as &[Option<String>],
    )
    .execute(connection)
    .await?;
    Ok(())
}

impl PersistHandle {
    pub async fn beat(&self, boot_id: i64) -> Result<(), PersistError> {
        let updated = sqlx::query!(
            "UPDATE state.boots SET heartbeat_at = now() WHERE id = $1",
            boot_id
        )
        .execute(&self.pool)
        .await?
        .rows_affected();
        if updated == 0 {
            return Err(PersistError::BootNotFound(boot_id));
        }
        self.memo::<LastBeat>()
            .0
            .store(millis_since_epoch(Instant::now()), Ordering::Relaxed);
        Ok(())
    }

    pub fn last_beat_age(&self) -> Option<Duration> {
        let at = self.memo::<LastBeat>().0.load(Ordering::Relaxed);
        if at == 0 {
            return None;
        }
        let now = millis_since_epoch(Instant::now());
        Some(Duration::from_millis(now.saturating_sub(at)))
    }

    pub fn set_last_beat_age(&self, age: Duration) {
        let now = millis_since_epoch(Instant::now());
        let age = u64::try_from(age.as_millis()).unwrap_or(u64::MAX);
        self.memo::<LastBeat>()
            .0
            .store(now.saturating_sub(age).max(1), Ordering::Relaxed);
    }

    pub async fn latest_boot_id_for(&self, machine: Uuid) -> Result<Option<i64>, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT boot_id AS "boot_id!" FROM state.machine_beat WHERE machine_uuid = $1"#,
            machine
        )
        .fetch_optional(&self.pool)
        .await?)
    }

    pub async fn record_capabilities(&self, rows: &[CapabilityRow]) -> Result<(), PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(());
        };
        let capabilities: Vec<String> = rows
            .iter()
            .map(|row| row.capability.as_str().to_owned())
            .collect();
        let oks: Vec<bool> = rows.iter().map(|row| row.ok).collect();
        let details: Vec<Option<String>> = rows.iter().map(|row| row.detail.clone()).collect();
        let mut connection = self.pool.acquire().await?;
        upsert_capabilities(&mut connection, machine, &capabilities, &oks, &details).await?;
        self.memo::<CapabilitiesMemo>().0.store(None);
        self.memo::<CapabilitiesVersion>()
            .0
            .send_modify(|version| *version += 1);
        Ok(())
    }

    pub fn capabilities_version(&self) -> u64 {
        *self.memo::<CapabilitiesVersion>().0.borrow()
    }

    pub fn capabilities_changes(&self) -> watch::Receiver<u64> {
        self.memo::<CapabilitiesVersion>().0.subscribe()
    }

    pub async fn capabilities(&self) -> Capabilities {
        let memo = self.memo::<CapabilitiesMemo>();
        if let Some(known) = memo.0.load_full() {
            return (*known).clone();
        }
        let Some(machine) = self.host_machine() else {
            return Capabilities::default();
        };
        match self.read_capabilities(machine).await {
            Ok(read) => {
                memo.0.store(Some(std::sync::Arc::new(read.clone())));
                read
            }
            Err(error) => {
                tracing::debug!(%error, "machine capabilities could not be read");
                Capabilities::default()
            }
        }
    }

    pub async fn read_capabilities(&self, machine: Uuid) -> Result<Capabilities, PersistError> {
        let rows = sqlx::query!(
            "SELECT capability, ok, detail, checked_at, since
               FROM projects.machine_capabilities WHERE machine_uuid = $1",
            machine
        )
        .fetch_all(&self.pool)
        .await?;
        Ok(Capabilities::from_rows(rows.into_iter().map(|row| {
            (
                row.capability,
                CapabilityState {
                    ok: row.ok,
                    detail: row.detail,
                    checked_at: row.checked_at,
                    since: row.since,
                },
            )
        })))
    }

    pub async fn record_sidecar(&self, version: &str) -> Result<(), PersistError> {
        let Some(machine) = self.host_machine() else {
            return Ok(());
        };
        sqlx::query!(
            "UPDATE projects.machines SET sidecar_version = $2, sidecar_seen_at = now()
              WHERE machine_uuid = $1",
            machine,
            version
        )
        .execute(&self.pool)
        .await?;
        Ok(())
    }

    pub async fn rename_machine(&self, machine: Uuid, name: &str) -> Result<(), PersistError> {
        let mut tx = self.pool.begin().await?;
        sqlx::query!("SET LOCAL mike.machine_rename = 'on'")
            .execute(&mut *tx)
            .await?;
        let renamed = sqlx::query!(
            "UPDATE projects.machines SET name = $2, name_source = 'operator'
              WHERE machine_uuid = $1",
            machine,
            name
        )
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if renamed == 0 {
            return Err(PersistError::MachineNotJoined(machine));
        }
        tx.commit().await?;
        Ok(())
    }

    pub async fn machines_now(&self) -> Result<Vec<MachineNow>, PersistError> {
        self.read_machines_now(None).await
    }

    pub async fn machine_now(&self, machine: Uuid) -> Result<Option<MachineNow>, PersistError> {
        Ok(self
            .read_machines_now(Some(machine))
            .await?
            .into_iter()
            .next())
    }

    pub async fn machine_by_name_or_uuid(
        &self,
        name_or_uuid: &str,
    ) -> Result<Option<MachineNow>, PersistError> {
        let wanted = name_or_uuid.trim();
        if let Ok(uuid) = Uuid::parse_str(wanted) {
            return self.machine_now(uuid).await;
        }
        Ok(self
            .machines_now()
            .await?
            .into_iter()
            .find(|machine| machine.name.eq_ignore_ascii_case(wanted)))
    }

    pub async fn machines_down(&self) -> Result<Vec<Uuid>, PersistError> {
        Ok(sqlx::query_scalar!(
            r#"SELECT machine_uuid AS "machine_uuid!" FROM state.machine_beat WHERE stale"#
        )
        .fetch_all(&self.pool)
        .await?)
    }

    async fn read_machines_now(
        &self,
        machine: Option<Uuid>,
    ) -> Result<Vec<MachineNow>, PersistError> {
        Ok(
            sqlx::query_file_as!(MachineNow, "src/machine_state/machines_now.sql", machine)
                .fetch_all(&self.pool)
                .await?,
        )
    }
}
