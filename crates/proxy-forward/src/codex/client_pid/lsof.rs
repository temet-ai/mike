use super::SocketEnds;

pub(super) fn holder(fields: &str, ends: SocketEnds) -> Option<i32> {
    let connection = format!("{}->{}", ends.client, ends.sidecar);
    let mut pid = None;
    for field in fields.lines() {
        if let Some(id) = field.strip_prefix('p') {
            pid = id.parse().ok();
        } else if field.strip_prefix('n') == Some(connection.as_str()) {
            return pid;
        }
    }
    None
}

#[cfg(test)]
#[path = "lsof_tests.rs"]
mod lsof_tests;
