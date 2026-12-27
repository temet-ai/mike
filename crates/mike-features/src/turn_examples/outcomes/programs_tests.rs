use super::READ_CLOSELY;
use crate::dossier::turn_receipts::Receipts;
use crate::turn_examples::tests::bash;

fn shipped(command: &str) -> Option<bool> {
    let receipts = Receipts::read(&[bash(command, "")], 1, READ_CLOSELY);
    receipts.shipped.known()
}

#[test]
fn tools_that_stay_on_this_machine_ship_nothing() {
    for command in [
        "tar -xf a.tar",
        "ffmpeg -i a.mp4 b.webm",
        "nice -n 10 uptime",
        "curl -fsSL https://example.org/a.json",
        "systemctl --user status mike",
        "python3 -c 'import sys; print(sys.version)'",
    ] {
        assert_eq!(shipped(command), Some(false), "{command}");
    }
}

#[test]
fn an_option_that_runs_or_sends_something_leaves_it_open() {
    for command in [
        "tar -I ./ship.sh -cf a.tar src",
        "tar --use-compress-program=./ship.sh -cf a.tar src",
        "tar --to-command=./ship.sh -xf a.tar",
        "ffmpeg -i a.mp4 rtmp://live.example.org/app",
        "ls | xargs ./ship.sh",
        "ls | xargs rm",
        "nice ./ship.sh",
        "curl -X POST https://example.org/a",
        "curl -d x=1 https://example.org/a",
        "wget --post-data=x https://example.org/a",
        "curl https://example.org/hooks/12",
        "curl https://example.org/deploy?app=1",
        "systemctl restart mike",
        "python3 ship.py",
    ] {
        assert_eq!(shipped(command), None, "{command}");
    }
}
