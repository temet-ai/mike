use super::STRICT;
use crate::dossier::turn_receipts::{Call, Receipts};
use crate::turn_examples::tests::bash;

fn read(command: &str) -> (Option<bool>, Option<bool>) {
    let receipts = Receipts::read(&[bash(command, "")], 1, STRICT);
    (receipts.shipped.known(), receipts.checked.known())
}

fn read_tool(tool_name: &str) -> (Option<bool>, Option<bool>) {
    let call = Call {
        tool_name: tool_name.to_owned(),
        ..Call::default()
    };
    let receipts = Receipts::read(&[call], 1, STRICT);
    (receipts.shipped.known(), receipts.checked.known())
}

#[test]
fn a_command_that_can_run_or_send_anything_proves_nothing() {
    for command in [
        "tar -I ./ship.sh -cf a.tar src",
        "tar -xf a.tar",
        "ffmpeg -i a.mp4 -f flv rtmp://live.example.org/app",
        "xargs -a commands.txt sh",
        "cat commands.txt | xargs -n 1",
        "convert a.png b.jpg",
        "awk 'BEGIN { system(\"git push\") }'",
        "sed -i 's/a/b/' config.yaml",
        "sed '1e git push' notes.txt",
        "cp -r build/. /srv/www",
        "tee /srv/www/index.html",
        "python3 - <<'PY'\nprint(1)\nPY",
        "python3 -c 'import helper'",
        "curl https://example.org/status",
        "ssh host uptime",
        "find . -name x -exec ./ship.sh {} +",
        "sort --compress-program=./ship.sh big.txt",
        "rg --pre ./ship.sh needle",
        "git -c core.pager=./ship.sh log",
        "git diff --ext-diff",
        "git checkout main",
        "bash scripts/x.sh",
        "./deploy.sh",
        "echo \"$(git push)\"",
        "echo \"`git push`\"",
        "cat <<EOF\n$(git push)\nEOF",
        "cat <<'END-1'\nx\nEND-1",
        "ls \"$(./verify.sh)\"",
        "ls \"$(case $x in a) git push;; esac)\"",
        "git branch -D old",
        "git remote add other /x",
        "git grep -O./ship.sh needle",
        "git grep \"-O./ship.sh\" needle",
        "git log '--output=x'",
    ] {
        assert_eq!(read(command), (None, None), "{command}");
    }
    for tool in [
        "Agent",
        "mcp__plugin_ask-kit_ask__ask",
        "Skill",
        "WebFetch",
        "mcp__playwright__browser_click",
        "mcp__claude-artifacts__publish_files",
    ] {
        assert_eq!(read_tool(tool), (None, None), "{tool}");
    }
}

#[test]
fn only_plain_readers_prove_that_nothing_happened() {
    for command in [
        "git status && ls -la | head -5",
        "sed -n '10,20p' src/lib.rs",
        "grep -rn needle src | sort | uniq -c",
        "git -C ../other log --oneline -3",
        "cat notes.md; wc -l notes.md",
        "echo \"on $(git branch --show-current 2>/dev/null) at $(date)\"",
        "sed -n '1,5p' \"$(git rev-parse --show-toplevel)/x.md\"",
        "cat <<EOF\n$(git log --oneline -3)\nEOF",
        "git remote -v; git worktree list; git stash list; git grep needle",
    ] {
        assert_eq!(read(command), (Some(false), Some(false)), "{command}");
    }
    for tool in [
        "Edit",
        "mcp__claude-artifacts__get_artifact",
        "mcp__mike__wait_for",
        "mcp__plugin_claude-platform_docs__get_doc",
    ] {
        assert_eq!(read_tool(tool), (Some(false), Some(false)), "{tool}");
    }
}

#[test]
fn a_shipment_and_a_check_are_settled_apart() {
    assert_eq!(read("cargo test"), (None, Some(true)));
    assert_eq!(read("git commit -qm x"), (Some(true), None));
    assert_eq!(read("diff old.txt new.txt"), (Some(false), None));
    assert_eq!(read("gh pr view 5"), (Some(false), None));
    assert_eq!(read("gh pr checks 5 --watch"), (Some(false), None));
    assert_eq!(read("git status && ./verify.sh"), (None, None));
}
