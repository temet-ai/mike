use std::fs;
use std::io;
use std::net::SocketAddrV4;

use super::SocketEnds;

const CODEX_PROCESS: &str = "codex";
const MS_PER_CLOCK_TICK: u64 = 10;
const BOOT_TIME_SLACK_MS: u64 = 2_000;
const SESSION_OPENS_WITHIN_MS: u64 = 10_000;

pub(super) async fn find(ends: SocketEnds, session_started_ms: Option<u64>) -> Option<i32> {
    tokio::task::spawn_blocking(move || scan(ends, session_started_ms))
        .await
        .ok()
        .flatten()
}

fn scan(ends: SocketEnds, session_started_ms: Option<u64>) -> Option<i32> {
    let table = fs::read_to_string("/proc/net/tcp").ok()?;
    let socket = client_socket(&table, ends)?;
    let link = format!("socket:[{}]", socket.inode);
    let mut unreadable = Vec::new();
    for pid in process_ids() {
        match holds(pid, &link) {
            Ok(true) => return Some(pid),
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied => unreadable.push(pid),
            _ => {}
        }
    }
    likeliest(
        &codex_processes(&unreadable, socket.uid),
        session_started_ms,
    )
}

#[derive(Debug, PartialEq, Eq)]
struct ClientSocket<'a> {
    uid: &'a str,
    inode: &'a str,
}

fn client_socket(table: &str, ends: SocketEnds) -> Option<ClientSocket<'_>> {
    let (local, remote) = (kernel_address(ends.client), kernel_address(ends.sidecar));
    table.lines().find_map(|row| {
        let columns: Vec<&str> = row.split_ascii_whitespace().collect();
        let matches =
            columns.get(1) == Some(&local.as_str()) && columns.get(2) == Some(&remote.as_str());
        matches.then_some(ClientSocket {
            uid: columns.get(7)?,
            inode: columns.get(9)?,
        })
    })
}

fn kernel_address(address: SocketAddrV4) -> String {
    let ip = u32::from_ne_bytes(address.ip().octets());
    format!("{ip:08X}:{:04X}", address.port())
}

fn process_ids() -> Vec<i32> {
    let mut ids: Vec<i32> = fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|entry| entry.file_name().to_str()?.parse().ok())
        .collect();
    ids.sort_unstable();
    ids
}

fn holds(pid: i32, link: &str) -> io::Result<bool> {
    Ok(fs::read_dir(format!("/proc/{pid}/fd"))?
        .flatten()
        .any(|fd| fs::read_link(fd.path()).is_ok_and(|target| target.as_os_str() == link)))
}

#[derive(Debug, Clone, Copy)]
struct CodexProcess {
    pid: i32,
    started_ms: Option<u64>,
}

fn codex_processes(pids: &[i32], uid: &str) -> Vec<CodexProcess> {
    let boot_ms = fs::read_to_string("/proc/stat")
        .ok()
        .and_then(|stat| boot_time_ms(&stat));
    let read = |pid: i32, file: &str| fs::read_to_string(format!("/proc/{pid}/{file}")).ok();
    pids.iter()
        .filter(|pid| read(**pid, "status").is_some_and(|status| is_codex_of(&status, uid)))
        .map(|pid| CodexProcess {
            pid: *pid,
            started_ms: read(*pid, "stat")
                .and_then(|stat| Some(boot_ms? + started_after_boot_ms(&stat)?)),
        })
        .collect()
}

fn is_codex_of(status: &str, uid: &str) -> bool {
    let first_value = |name: &str| {
        status
            .lines()
            .find_map(|line| line.strip_prefix(name)?.split_ascii_whitespace().next())
    };
    first_value("Name:") == Some(CODEX_PROCESS) && first_value("Uid:") == Some(uid)
}

fn boot_time_ms(stat: &str) -> Option<u64> {
    let seconds: u64 = stat
        .lines()
        .find_map(|line| line.strip_prefix("btime "))?
        .trim()
        .parse()
        .ok()?;
    Some(seconds * 1_000)
}

fn started_after_boot_ms(stat: &str) -> Option<u64> {
    let (_, after_name) = stat.rsplit_once(')')?;
    let ticks: u64 = after_name.split_ascii_whitespace().nth(19)?.parse().ok()?;
    Some(ticks * MS_PER_CLOCK_TICK)
}

fn likeliest(processes: &[CodexProcess], session_started_ms: Option<u64>) -> Option<i32> {
    if let [only] = processes {
        return Some(only.pid);
    }
    let session = session_started_ms?;
    let mut opened_it = processes.iter().filter(|process| {
        process.started_ms.is_some_and(|started| {
            session + BOOT_TIME_SLACK_MS >= started && session <= started + SESSION_OPENS_WITHIN_MS
        })
    });
    let first = opened_it.next()?;
    opened_it.next().is_none().then_some(first.pid)
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod linux_tests;
