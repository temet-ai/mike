use super::holder;
use crate::codex::client_pid::SocketEnds;

const LISTED: &str = "p15131\nf10\nn127.0.0.1:9987->127.0.0.1:63643\n\
                      p61200\nf11\nn127.0.0.1:63643->127.0.0.1:9987\n";

fn ends(client: &str) -> anyhow::Result<SocketEnds> {
    Ok(SocketEnds {
        client: client.parse()?,
        sidecar: "127.0.0.1:9987".parse()?,
    })
}

#[test]
fn the_process_on_the_client_end_is_named_not_the_sidecar() -> anyhow::Result<()> {
    assert_eq!(holder(LISTED, ends("127.0.0.1:63643")?), Some(61200));
    Ok(())
}

#[test]
fn a_connection_lsof_did_not_list_has_no_holder() -> anyhow::Result<()> {
    assert_eq!(holder(LISTED, ends("127.0.0.1:50000")?), None);
    assert_eq!(holder("", ends("127.0.0.1:63643")?), None);
    Ok(())
}
