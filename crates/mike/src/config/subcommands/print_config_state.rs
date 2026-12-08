use std::fmt::Write as _;

use uuid::Uuid;

use crate::settings::{SETTINGS_META, SettingApplies};
use crate::store::persistence::PersistHandle;
use crate::store::persistence::state::mike_now::MikeNowRow;
use crate::store::persistence::state::settings_in_force::SettingInForceRow;

#[derive(Debug, Default)]
pub(super) struct InForceReport {
    pub(super) machines: Vec<MikeNowRow>,
    pub(super) chosen: Option<Uuid>,
    pub(super) keys: Vec<SettingInForceRow>,
}

fn choose(machines: &[MikeNowRow], wanted: Option<&str>, own: Option<Uuid>) -> Option<Uuid> {
    match wanted {
        Some(wanted) => machines
            .iter()
            .find(|row| {
                row.name.as_deref() == Some(wanted) || row.machine_uuid.to_string() == wanted
            })
            .map(|row| row.machine_uuid),
        None => own,
    }
}

pub(super) async fn read(persist: &PersistHandle, wanted: Option<&str>) -> InForceReport {
    let machines = persist.read_mike_now(None).await.unwrap_or_default();
    let own = crate::machine_identity::load_default()
        .await
        .ok()
        .map(|identity| identity.machine_uuid);
    let chosen = choose(&machines, wanted, own);
    let keys = match chosen {
        Some(machine) => persist
            .load_settings_in_force_view(machine)
            .await
            .unwrap_or_default(),
        None => Vec::new(),
    };
    InForceReport {
        machines,
        chosen,
        keys,
    }
}

fn applies(key: &str) -> &'static str {
    match SETTINGS_META.iter().find(|meta| meta.key == key) {
        Some(meta) if meta.applies == SettingApplies::OnRestart => "on restart",
        Some(_) => "live",
        None => "toggle",
    }
}

fn machine_line(row: &MikeNowRow) -> String {
    let behind = if row.settings_behind == Some(true) {
        " BEHIND"
    } else {
        ""
    };
    let pending = row
        .restart_pending
        .as_ref()
        .filter(|keys| !keys.is_empty())
        .map(|keys| format!(", restart pending: {}", keys.join(", ")))
        .unwrap_or_default();
    format!(
        "#   {:<12} version {} of {}{behind}{pending}\n",
        row.name.as_deref().unwrap_or("?"),
        row.settings_version
            .map_or_else(|| "unknown".to_owned(), |v| v.to_string()),
        row.generation_now
            .map_or_else(|| "unknown".to_owned(), |v| v.to_string()),
    )
}

pub(super) fn render(report: &InForceReport) -> String {
    let mut out = String::from(
        "\n# SETTINGS IN FORCE: each machine's loaded version against the current generation.\n",
    );
    for row in &report.machines {
        out.push_str(&machine_line(row));
    }
    let Some(machine) = report.chosen else {
        out.push_str("#   no machine chosen; pass --machine <name|uuid>\n");
        return out;
    };
    let _ = writeln!(
        out,
        "# Keys in force on {machine} (source, changed at, applies):"
    );
    for key in &report.keys {
        let _ = writeln!(
            out,
            "#   {} = {} [{}; {}; {}]",
            key.key,
            if super::print_config::is_secret_key(&key.key) {
                "<redacted>".to_owned()
            } else {
                key.value.to_string()
            },
            key.source,
            key.changed_at
                .map_or_else(|| "never".to_owned(), |at| at.to_rfc3339()),
            applies(&key.key),
        );
    }
    out
}
