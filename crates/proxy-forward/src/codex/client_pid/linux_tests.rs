use super::*;

const TABLE: &str = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:2703 0100007F:C001 01 00000000:00000000 00:00000000 00000000  1000        0 111 1 0
   1: 0100007F:C001 0100007F:2703 01 00000000:00000000 00:00000000 00000000  1000        0 222 1 0
";

fn process(pid: i32, started_ms: u64) -> CodexProcess {
    CodexProcess {
        pid,
        started_ms: Some(started_ms),
    }
}

#[test]
fn the_client_end_of_the_connection_is_found_not_the_sidecar_end() -> anyhow::Result<()> {
    let ends = SocketEnds {
        client: "127.0.0.1:49153".parse()?,
        sidecar: "127.0.0.1:9987".parse()?,
    };
    assert_eq!(
        client_socket(TABLE, ends),
        Some(ClientSocket {
            uid: "1000",
            inode: "222"
        })
    );
    let other = SocketEnds {
        client: "127.0.0.1:49154".parse()?,
        ..ends
    };
    assert_eq!(client_socket(TABLE, other), None);
    Ok(())
}

#[test]
fn only_codex_of_the_same_user_counts() {
    let status = "Name:\tcodex\nUmask:\t0022\nUid:\t1000\t1000\t1000\t1000\n";
    assert!(is_codex_of(status, "1000"));
    assert!(!is_codex_of(status, "0"));
    assert!(!is_codex_of(
        "Name:\tcodex-linux-san\nUid:\t1000\t1000\n",
        "1000"
    ));
}

#[test]
fn process_start_is_read_past_a_name_with_spaces_and_brackets() {
    let stat = "42 (a) (b) S 1 42 42 0 -1 4194560 1 0 0 0 1 2 0 0 20 0 9 0 12345 1 1";
    assert_eq!(started_after_boot_ms(stat), Some(123_450));
    assert_eq!(
        boot_time_ms("cpu 1 2\nbtime 1700\nprocesses 3\n"),
        Some(1_700_000)
    );
}

#[test]
fn the_only_codex_is_taken_whenever_its_session_started() {
    assert_eq!(likeliest(&[process(7, 50_000)], None), Some(7));
    assert_eq!(likeliest(&[process(7, 50_000)], Some(9_000_000)), Some(7));
}

#[test]
fn among_several_the_one_that_started_just_before_the_session_is_taken() {
    let running = [process(7, 50_000), process(8, 90_000), process(9, 200_000)];
    assert_eq!(likeliest(&running, Some(90_400)), Some(8));
    assert_eq!(likeliest(&running, Some(88_500)), Some(8));
    assert_eq!(likeliest(&running, Some(150_000)), None);
    assert_eq!(likeliest(&running, None), None);
}

#[test]
fn two_that_fit_the_session_leave_it_unnamed() {
    let running = [process(7, 90_000), process(8, 90_100)];
    assert_eq!(likeliest(&running, Some(90_400)), None);
    assert_eq!(likeliest(&[], Some(90_400)), None);
}
