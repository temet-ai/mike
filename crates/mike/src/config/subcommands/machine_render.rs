use std::fmt::Write as _;

use chrono::{DateTime, Local, Utc};

use crate::machine_state::MachineNow;

const LABEL_WIDTH: usize = 14;

pub(super) fn short_sha(sha: &str) -> &str {
    sha.get(..9).unwrap_or(sha)
}

pub(super) fn age(secs: f64) -> String {
    let secs = secs.max(0.0).round() as u64;
    match secs {
        0..120 => format!("{secs} s"),
        120..7_200 => format!("{} min", secs / 60),
        7_200..172_800 => format!("{} h", secs / 3_600),
        _ => format!("{} d", secs / 86_400),
    }
}

pub(super) fn up_text(machine: &MachineNow) -> String {
    let heartbeat = machine.heartbeat_age_secs.map(age);
    match (machine.up_basis.as_str(), heartbeat) {
        ("heartbeat", Some(heartbeat)) => format!("up (heartbeat {heartbeat})"),
        ("down", Some(heartbeat)) => format!("down (heartbeat {heartbeat})"),
        ("down", None) => "down".to_owned(),
        (basis, _) if machine.up => format!("up ({basis})"),
        (basis, _) => format!("down ({basis})"),
    }
}

fn local_time(at: DateTime<Utc>) -> String {
    at.with_timezone(&Local)
        .format("%Y-%m-%d %H:%M:%S %:z")
        .to_string()
}

fn build_text(machine: &MachineNow) -> String {
    let Some(sha) = machine.build_sha.as_deref() else {
        return match machine.started_at {
            Some(started) => format!("unknown, booted {}", local_time(started)),
            None => "unknown (no boot recorded)".to_owned(),
        };
    };
    let version = machine
        .build_version
        .as_deref()
        .map(|version| format!(" {version}"))
        .unwrap_or_default();
    let booted = machine
        .started_at
        .map(|started| format!(", booted {}", local_time(started)))
        .unwrap_or_default();
    format!(
        "{}{version}{booted}{}",
        short_sha(sha),
        behind_text(machine)
    )
}

fn behind_text(machine: &MachineNow) -> String {
    if !machine.behind {
        return String::new();
    }
    let newest = machine
        .newest_build_sha
        .as_deref()
        .map_or("unknown", short_sha);
    format!(", behind {newest}: holds no worker role")
}

fn sidecar_text(machine: &MachineNow, now: DateTime<Utc>) -> String {
    let Some(seen) = machine.sidecar_seen_at else {
        return "none seen".to_owned();
    };
    let version = machine
        .sidecar_version
        .as_deref()
        .unwrap_or("unknown version");
    let state = if machine.sidecar_up { "up" } else { "down" };
    let seen_secs = (now - seen).num_milliseconds() as f64 / 1000.0;
    format!("{version}, {state}, seen {} ago", age(seen_secs))
}

fn name_text(machine: &MachineNow) -> String {
    let source = match machine.name_source.as_str() {
        "operator" => "set by the operator",
        _ => "from the hostname",
    };
    let host = machine.host_name.as_deref().unwrap_or("unknown");
    format!("{source}; hostname {host}")
}

fn line(out: &mut String, label: &str, value: &str) {
    let _ = writeln!(out, "  {label:<LABEL_WIDTH$}{value}");
}

fn capabilities_text(out: &mut String, machine: &MachineNow) {
    if !machine.caps_known {
        line(out, "capabilities", "capabilities unknown");
        return;
    }
    let _ = writeln!(out, "  capabilities");
    let mut rows: Vec<_> = machine.capabilities().rows.iter().collect();
    rows.sort_by(|left, right| left.0.cmp(right.0));
    let width = rows.iter().map(|(name, _)| name.len()).max().unwrap_or(0);
    for (name, state) in rows {
        let ok = if state.ok { "ok" } else { "false" };
        let detail = state.detail.as_deref().unwrap_or("");
        let row = format!("    {name:<width$}  {ok:<5}  {detail}");
        let _ = writeln!(out, "{}", row.trim_end());
    }
}

pub(super) fn render_machine(machine: &MachineNow, now: DateTime<Utc>) -> String {
    let mut out = format!("{}  {}\n", machine.name, machine.machine_uuid);
    line(&mut out, "name", &name_text(machine));
    line(&mut out, "build", &build_text(machine));
    line(&mut out, "state", &up_text(machine));
    line(&mut out, "sidecar", &sidecar_text(machine, now));
    let roles = if machine.roles.is_empty() {
        "none".to_owned()
    } else {
        machine.roles.join(", ")
    };
    line(&mut out, "roles", &roles);
    capabilities_text(&mut out, machine);
    out.trim_end().to_owned()
}

pub(super) fn render_machines(machines: &[MachineNow], now: DateTime<Utc>) -> String {
    machines
        .iter()
        .map(|machine| render_machine(machine, now))
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use uuid::Uuid;

    use super::*;

    fn machine(behind: bool) -> MachineNow {
        MachineNow {
            machine_uuid: Uuid::new_v4(),
            name: "infra".to_owned(),
            name_source: "host".to_owned(),
            host_name: Some("infra".to_owned()),
            version: 1,
            boot_id: Some(1),
            build_sha: Some("5476c35e7aaaaaaa".to_owned()),
            build_version: Some("0.1.0".to_owned()),
            started_at: None,
            heartbeat_at: None,
            heartbeat_age_secs: Some(10.0),
            up: true,
            up_basis: "heartbeat".to_owned(),
            caps_known: false,
            capabilities: sqlx::types::Json(Default::default()),
            roles: Vec::new(),
            sidecar_version: None,
            sidecar_seen_at: None,
            sidecar_up: false,
            build_committed_at: None,
            behind,
            newest_build_sha: Some("f65e1127b04e6eca".to_owned()),
        }
    }

    #[test]
    fn build_text_behind_machine_names_newer_build() {
        assert_eq!(
            build_text(&machine(true)),
            "5476c35e7 0.1.0, behind f65e1127b: holds no worker role"
        );
    }

    #[test]
    fn build_text_current_machine_says_nothing_of_newer_build() {
        assert_eq!(build_text(&machine(false)), "5476c35e7 0.1.0");
    }
}
