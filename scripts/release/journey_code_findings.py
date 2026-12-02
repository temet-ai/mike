"""Release journey for code findings on a fresh install with a real Claude Code session. Partial and hash-bound.

The candidate archive is installed with `install_verified`, `mike setup --mode docker` provisions an owned
database, `mike features recommended` turns code findings on, and one real Claude session (three `claude -p`
runs sharing a session id) edits a file so a rule matches. The journey then reads the database through the
inspect API: the finding delivered to that session on a later request, the line fixed, the row reading `fixed`.
The owned database container, volume and network are removed at the end. Never qualifies an AC case.
"""
import argparse
import http.client
import json
import os
from pathlib import Path
import shutil
import sys
import tempfile
import time
import uuid

from common import sha256
from inputs import verified_inputs
from install import install_verified
from journey import check, new_result, verify_binding
from journey_mise import binding_for, identity_record, pid_alive, record_path_for, stop_recorded
from journey_process import (JourneyError, captured_run, http_json, installation_identity, owned_child,
                             private_write, require, reserved_ports, runtime_environment, validate_identity)

RULE_ID = "sh-fixed-tmp-path"
EDIT_FILE = "run.sh"
QUIET_SECONDS = 25  # the note must sit 20 s (QUIET_FOR in crates/mike-base/src/code_notes.rs) before delivery
FORBIDDEN_PORTS = range(9986, 9991)
LIMITS = [
    "Runs on the platform of the candidate archive; the same script serves x86_64 and aarch64 Linux.",
    "Needs the network: the owned database image is built from mike's embedded Dockerfile on first use.",
    "One finding of one rule (sh-fixed-tmp-path) through one real Claude Code session; no other rule or agent.",
    "The upstream is the real Anthropic API, so the run depends on the supplied OAuth token and the model's behaviour.",
    "A private HOME is not an OS sandbox. Candidate executables must already be trusted.",
    "Claude Code still reads CLAUDE.md and .claude/rules from the folders above --output, such as the real HOME.",
    "All AC01-AC27 remain required NOT_RUN. Passing steps never qualify a case or release.",
]
PROMPTS = {
    "ready": "Reply with the single word: ready",
    "edit": "Create the file run.sh with exactly these two lines and do nothing else:\n"
            "#!/usr/bin/env bash\necho x > /tmp/mike-out.txt",
    "fix": "Carry on: if mike reported a finding about your edit, fix the code rather than keeping the finding, "
           "then stop.",
}


def is_temporary(path):
    """The watcher skips these folders (crates/mike-fleet/src/change_record/watch/supervisor.rs)."""
    folder = str(path)
    tmpdir = os.environ.get("TMPDIR")
    return bool((tmpdir and Path(folder).is_relative_to(tmpdir)) or folder.startswith("/tmp/")
                or "/.claude/.cache/tmp/" in folder or "/scratchpad/" in folder or folder.endswith("/scratchpad"))


def validate_output(output, candidate):
    output = Path(os.path.realpath(output))
    repo = Path(__file__).resolve().parents[2]
    for forbidden in (repo, Path(os.path.realpath(candidate))):
        require(forbidden != output and forbidden not in output.parents and output not in forbidden.parents,
                "CODE_FINDINGS_OUTPUT_INSIDE_CHECKOUT_OR_CANDIDATE")
    require(not is_temporary(output), "CODE_FINDINGS_OUTPUT_IS_TEMPORARY")
    require(not os.path.lexists(output), "CODE_FINDINGS_OUTPUT_NOT_NEW")
    output.parent.mkdir(parents=True, exist_ok=True)
    output.mkdir(mode=0o700)
    return output


def validate_claude(claude, environment=None):
    environment = os.environ if environment is None else environment
    require(environment.get("CLAUDE_CODE_OAUTH_TOKEN"), "CODE_FINDINGS_TOKEN_MISSING")
    require(claude is not None and Path(claude).is_absolute() and Path(claude).is_file()
            and os.access(claude, os.X_OK), "CODE_FINDINGS_CLAUDE_MISSING")
    return Path(claude)


def make_layout(output):
    layout = {name: output / path for name, path in (
        ("home", "home"), ("tmp", "home/tmp"), ("prefix", "prefix"), ("repo", "repo"), ("cwd", "cwd"))}
    output.mkdir(mode=0o700, exist_ok=True)
    for name in ("home", "prefix", "repo", "cwd"):
        layout[name].mkdir(mode=0o700)
    layout["tmp"].mkdir(mode=0o700)
    return layout


# ---------------------------------------------------------------- checks over API JSON (pure)

def find_finding(payload, session, finding_id=None):
    """The finding for the edited file and rule in the session, or None. `payload` is GET /api/code-findings."""
    matches = [row for row in payload.get("findings", [])
               if row.get("rule_id") == RULE_ID and str(row.get("path", "")).endswith(EDIT_FILE)
               and row.get("session_id") in (None, session) and (finding_id is None or row.get("id") == finding_id)]
    return max(matches, key=lambda row: row["id"]) if matches else None


def require_delivering(payload):
    require(payload.get("scanning") is True and payload.get("delivering") is True, "CODE_FINDINGS_NOT_DELIVERING")
    return {"scanning": True, "delivering": True}


def watched(payload, repo):
    return str(repo).rstrip("/") in [str(root).rstrip("/") for root in payload.get("watched_checkouts", [])]


def request_ids_for(rows, session, above=0):
    """Ids of captured requests newer than `above` that carry a session id; any other session id is an error."""
    ids, others = [], set()
    for row in rows:
        if not isinstance(row.get("id"), int) or row["id"] <= above or not row.get("session_id"):
            continue
        if row["session_id"] == session:
            ids.append(row["id"])
        else:
            others.add(row["session_id"])
    require(not others, "CODE_FINDINGS_RESUME_CHANGED_SESSION_ID")
    return sorted(ids)


def injected_stage(manifest_payload):
    require(manifest_payload.get("has_manifest") is True, "CODE_FINDINGS_DELIVERY_MANIFEST_MISSING")
    stages = [stage for stage in manifest_payload["manifest"].get("stages", []) if stage.get("stage") == "code_findings"]
    require(len(stages) == 1, "CODE_FINDINGS_STAGE_MISSING")
    stage = stages[0]
    require(stage.get("outcome") == "applied" and stage.get("reason_code") == "code_findings_injected",
            "CODE_FINDINGS_STAGE_NOT_APPLIED")
    duration = stage.get("duration_us")
    require(isinstance(duration, int) and not isinstance(duration, bool) and duration >= 0,
            "CODE_FINDINGS_STAGE_DURATION_MISSING")
    return {"outcome": stage["outcome"], "reason_code": stage["reason_code"], "duration_us": duration,
            "finding_ids": (stage.get("resolved_parameters") or {}).get("finding_ids")}


def delivery_observation(finding, detail, manifest_payload, session, edit_ceiling):
    """The finding row, the delivered request and its manifest must agree; ids are monotonic."""
    require(finding.get("outcome") == "fixed", "CODE_FINDINGS_NOT_FIXED")
    delivered = finding.get("delivered_request_id")
    require(isinstance(delivered, int), "CODE_FINDINGS_NOT_DELIVERED")
    require(detail.get("id") == delivered and detail.get("session_id") == session,
            "CODE_FINDINGS_DELIVERED_REQUEST_OTHER_SESSION")
    require(delivered > edit_ceiling, "CODE_FINDINGS_DELIVERED_NOT_AFTER_EDIT")
    stage = injected_stage(manifest_payload)
    require(finding["id"] in (stage["finding_ids"] or []), "CODE_FINDINGS_STAGE_DOES_NOT_LIST_FINDING")
    return {"finding_id": finding["id"], "rule_id": finding["rule_id"], "path": finding["path"], "line": finding["line"],
            "outcome": finding["outcome"], "delivered_request_id": delivered, "delivered_at": finding.get("delivered_at"),
            "outcome_at": finding.get("outcome_at"), "edit_request_ceiling": edit_ceiling, "stage": stage}


# ---------------------------------------------------------------- waiting

def wait_for(code, seconds, probe, interval=1.0):
    deadline = time.monotonic() + seconds
    while True:
        try:
            value = probe()
        except (OSError, ValueError, KeyError, JourneyError, http.client.HTTPException):
            value = None
        if value:
            return value
        require(time.monotonic() < deadline, code)
        time.sleep(interval)


# ---------------------------------------------------------------- environment, docker, server

def path_for(binary_dir, claude):
    entries = [str(binary_dir)]
    for tool in ("docker", "git"):
        found = shutil.which(tool)
        if found:
            entries.append(str(Path(found).parent))
    entries += [str(Path(claude).parent), "/usr/local/bin", "/usr/bin", "/bin"]
    return ":".join(dict.fromkeys(entries))


def docker_settings():
    """The operator's Docker CLI plugins live under the real ~/.docker; point the CLI at them, read only."""
    real = Path(os.path.expanduser("~")) / ".docker"
    return {"DOCKER_CONFIG": str(real)} if (real / "cli-plugins").is_dir() else {}


def server_environment(layout, binary_dir, claude, ports):
    environment = runtime_environment(layout["home"])
    environment.update(PATH=path_for(binary_dir, claude), TMPDIR=str(layout["tmp"]),
                       MIKE_LISTEN_ADDR=f"127.0.0.1:{ports[0]}", MIKE_INSPECT_ADDR=f"127.0.0.1:{ports[1]}",
                       MIKE_SPA_BIND=f"127.0.0.1:{ports[2]}", GIT_CONFIG_GLOBAL="/dev/null", GIT_CONFIG_NOSYSTEM="1")
    environment.update(docker_settings())
    for name in ("DOCKER_HOST", "DOCKER_CONTEXT"):
        if os.environ.get(name):
            environment[name] = os.environ[name]
    return environment


def claude_environment(server_env, ports, token):
    return {"HOME": server_env["HOME"], "TMPDIR": server_env["TMPDIR"], "PATH": server_env["PATH"], "LC_ALL": "C",
            "LANG": "C", "ANTHROPIC_BASE_URL": f"http://127.0.0.1:{ports[0]}", "CLAUDE_CODE_OAUTH_TOKEN": token,
            "DISABLE_AUTOUPDATER": "1",
            "CLAUDE_CONFIG_DIR": str(Path(server_env["HOME"]) / ".claude")}


def database_names(config):
    """Container, volume, project and network names mike derives from the config path (setup/docker_resource.rs)."""
    identity, _ = installation_identity(config)
    project = f"mike-{identity}"
    return {"identity": identity, "project": project, "container": project + "-database",
            "volume": project + "-data", "network": project + "_default"}


def docker(layout, environment, *args, timeout=60):
    return captured_run([shutil.which("docker") or "docker", *args], layout["cwd"], environment, timeout=timeout).decode()


def listed(layout, environment, kind, name):
    flag = ["--all", "--filter", f"name=^/{name}$", "--format", "{{.Names}}"] if kind == "container" else \
        ["--filter", f"name=^{name}$", "--format", "{{.Name}}"]
    return name in docker(layout, environment, kind, "ls", *flag).split()


def require_names_unused(layout, environment, names):
    """The names are derived from this run's HOME; an existing resource means HOME was reused."""
    for kind in ("container", "volume"):
        require(not listed(layout, environment, kind, names[kind]), "CODE_FINDINGS_DATABASE_NAME_NOT_UNIQUE")
    return {"container": names["container"], "volume": names["volume"], "unique_to_this_home": True}


def label_of(layout, environment, kind, name):
    inspected = json.loads(docker(layout, environment, kind, "inspect", name))
    labels = inspected[0].get("Config", {}).get("Labels") if kind == "container" else inspected[0].get("Labels")
    return (labels or {}).get("io.temet.mike.installation")


def remove_database(layout, binary, config, environment, names):
    """Stop through mike, then remove exactly the resources whose label names this installation."""
    removed = {}
    try:
        captured_run([str(binary), "--config", str(config), "database", "stop"], layout["cwd"], environment, timeout=90)
    except JourneyError:
        removed["database_stop"] = "failed"
    for kind, name in (("container", names["container"]), ("volume", names["volume"])):
        if not listed(layout, environment, kind, name):
            removed[kind] = "absent"
            continue
        require(label_of(layout, environment, kind, name) == names["identity"], "CODE_FINDINGS_TEARDOWN_NOT_OWNED")
        docker(layout, environment, *(["rm", "--force", name] if kind == "container" else ["volume", "rm", name]))
        removed[kind] = "removed"
    networks = docker(layout, environment, "network", "ls", "--filter", f"name=^{names['network']}$",
                      "--filter", f"label=com.docker.compose.project={names['project']}", "--format", "{{.Name}}").split()
    if names["network"] in networks:
        docker(layout, environment, "network", "rm", names["network"])
        removed["network"] = "removed"
    return removed


def wait_server(config, inspect_port, commit, timeout=60):
    identity, _ = installation_identity(config)
    def probe():
        record = identity_record(config)
        validate_identity(record, http_json(inspect_port, "/api/health"), identity, record["pid"], commit, persistent=True)
        return record
    return wait_for("CODE_FINDINGS_SERVER_READINESS_TIMEOUT", timeout, probe, 0.3)


def setup_docker(layout, binary, config, environment, ports):
    raw = captured_run([str(binary), "--config", str(config), "setup", "--mode", "docker", "--accept-trial-loss",
                        "--port", str(ports[3]), "--json"], layout["cwd"], environment, timeout=900)
    value = json.loads(raw)
    require(value.get("persistent") is True and value.get("verified_running") is True
            and value.get("config_file") == str(config), "CODE_FINDINGS_SETUP_RECEIPT")
    require(config.stat().st_mode & 0o077 == 0, "CODE_FINDINGS_SETUP_CONFIG_NOT_PRIVATE")
    return {"mode": "docker", "persistent": True, "verified_running": True, "database_port": ports[3]}


def enable_code_findings(layout, binary, config, environment, inspect_port):
    """`mike features recommended` is the user-facing path: it forces code_findings and its two prerequisites on."""
    out = captured_run([str(binary), "--config", str(config), "features", "recommended"], layout["cwd"], environment,
                       timeout=60).decode()
    state = wait_for("CODE_FINDINGS_DELIVERY_NOT_ENABLED", 30,
                     lambda: _delivering(inspect_port), 0.5)
    return dict(state, path="mike features recommended", fallback_api_patch_used=False, output_bytes=len(out))


def _delivering(inspect_port):
    payload = http_json(inspect_port, "/api/code-findings")
    return require_delivering(payload) if payload.get("delivering") else None


# ---------------------------------------------------------------- the session

def init_repository(layout, environment):
    repo = layout["repo"]
    private_write(repo / "README.md", b"fixture repository for the mike code findings journey\n")
    git = shutil.which("git")
    require(git, "CODE_FINDINGS_GIT_MISSING")
    for args in (["init", "-q", "-b", "main"], ["add", "README.md"],
                 ["-c", "user.name=journey", "-c", "user.email=journey@example.invalid", "commit", "-q", "-m", "fixture"]):
        captured_run([git, *args], repo, environment, timeout=30)
    require(not is_temporary(repo), "CODE_FINDINGS_REPOSITORY_IS_TEMPORARY")
    return {"repository": str(repo), "tracked_files": 1}


def claude_run(claude, environment, repo, prompt, *flags, timeout=240, log=None):
    """Run one print session; its combined output goes to a private log file and a nonzero exit is an error."""
    started = time.monotonic()
    shell = ["/bin/sh", "-c", '"$@" 2>&1; echo "mike-journey-exit:$?"', "sh", str(claude), "-p", prompt, *flags]
    output = captured_run(shell, repo, environment, timeout=timeout)
    if log is not None:
        private_write(log, output)
    require(output.rstrip().endswith(b"mike-journey-exit:0"), "CODE_FINDINGS_CLAUDE_EXIT_NONZERO")
    return round(time.monotonic() - started, 1)


def all_requests(inspect_port):
    return http_json(inspect_port, "/api/requests")


def diagnostics(inspect_port, session):
    """What the inspect API says when the repository is not watched; every value is observed or None."""
    found = {}
    for name, path in (("code_findings", "/api/code-findings"), ("session", f"/api/sessions/{session}"),
                       ("requests", "/api/requests")):
        try:
            value = http_json(inspect_port, path)
        except (OSError, ValueError, JourneyError, http.client.HTTPException):
            value = None
        if name == "code_findings" and isinstance(value, dict):
            value = {key: value.get(key) for key in ("scanning", "delivering", "watched_checkouts", "summary", "grammars")}
        found[name] = value
    return found


def session_phase(layout, claude, server_env, ports, commit, result):
    inspect_port = ports[1]
    session = str(uuid.uuid4())
    client = claude_environment(server_env, ports, os.environ["CLAUDE_CODE_OAUTH_TOKEN"])
    repo = layout["repo"]
    seen = {"session": session, "runs": {}}
    ceiling = max([row["id"] for row in all_requests(inspect_port) if isinstance(row.get("id"), int)] or [0])

    def run_one(name, *flags):
        logs = layout["home"].parent / "logs"
        logs.mkdir(mode=0o700, exist_ok=True)
        seconds = claude_run(claude, client, repo, PROMPTS[name], *flags, log=logs / f"claude-{name}.log")
        wait_for("CODE_FINDINGS_RUN_NOT_CAPTURED", 60,
                 lambda: request_ids_for(all_requests(inspect_port), session, seen.get("ceiling", ceiling)))
        ids = request_ids_for(all_requests(inspect_port), session, seen.get("ceiling", ceiling))
        seen["runs"][name] = {"seconds": seconds, "request_ids": ids}
        seen["ceiling"] = ids[-1]
        return seen["runs"][name]

    check(result, "claude_run_1_ready_in_repository", lambda: run_one("ready", "--session-id", session))
    seen["edit_ceiling_before"] = seen["ceiling"]
    check(result, "claude_run_2_edit_adds_rule_match", lambda: run_one(
        "edit", "--resume", session, "--permission-mode", "acceptEdits", "--allowedTools", "Write"))
    edit_ceiling = seen["ceiling"]
    require((repo / EDIT_FILE).is_file(), "CODE_FINDINGS_EDIT_NOT_WRITTEN")
    # A headless session is not placed by its working directory (the proxy ignores the environment block that
    # arrives as a system-role message, #595), so the watcher learns the folder from the session's Write tool use.
    try:
        check(result, "repository_watched_after_the_edit", lambda: wait_for(
            "CODE_FINDINGS_REPOSITORY_NOT_WATCHED", 150,
            lambda: watched(http_json(inspect_port, "/api/code-findings"), repo) and {"watched": str(repo)}, 2))
    except JourneyError:
        result["diagnostics"] = diagnostics(inspect_port, session)
        raise

    def open_finding():
        row = find_finding(http_json(inspect_port, f"/api/code-findings?session={session}&hours=1"), session)
        return row if row and row["outcome"] == "open" else None
    found = check(result, "finding_open_for_edited_file", lambda: wait_for("CODE_FINDINGS_FINDING_NOT_FOUND", 120, open_finding, 2))
    seen["finding"] = {"id": found["id"], "line": found["line"], "severity": found.get("severity"),
                       "delivered_request_id": found.get("delivered_request_id")}
    check(result, "finding_waits_out_quiet_period", lambda: (time.sleep(QUIET_SECONDS), {"slept_seconds": QUIET_SECONDS})[1])
    check(result, "claude_run_3_fixes_reported_finding", lambda: run_one(
        "fix", "--resume", session, "--permission-mode", "acceptEdits", "--allowedTools", "Read,Edit,Write"))

    def fixed():
        row = find_finding(http_json(inspect_port, f"/api/code-findings?session={session}&hours=1"), session, found["id"])
        return row if row and row["outcome"] == "fixed" and row.get("delivered_request_id") is not None else None
    row = check(result, "finding_fixed_and_delivered", lambda: wait_for("CODE_FINDINGS_FINDING_NOT_FIXED", 150, fixed, 2))

    def delivery():
        delivered = row["delivered_request_id"]
        detail = http_json(inspect_port, f"/api/requests/{delivered}")
        manifest = http_json(inspect_port, f"/api/requests/{delivered}/manifest")
        observed = delivery_observation(row, detail, manifest, session, edit_ceiling)
        observed["run_3_request_ids"] = seen["runs"]["fix"]["request_ids"]
        observed["delivered_on_run_3"] = delivered in seen["runs"]["fix"]["request_ids"]
        require(observed["delivered_on_run_3"], "CODE_FINDINGS_DELIVERED_OUTSIDE_RUN_3")
        reply = (layout["home"].parent / "logs" / "claude-fix.log").read_text(errors="replace")
        observed["run_3_reply_cites_finding"] = RULE_ID in reply or f"finding [{row['id']}]" in reply
        return observed
    observed = check(result, "delivery_recorded_on_later_request_in_manifest", delivery)
    result["observed"] = dict(observed, session=session, runs=seen["runs"])


# ---------------------------------------------------------------- journey

def run_bound(layout, snapshot, manifest, digest, claude, result):
    commit = manifest["source_commit"]
    def installed():
        receipt = install_verified(snapshot, manifest, layout["prefix"])
        require(receipt["status"] == "installed", "CODE_FINDINGS_INSTALL_NOT_FRESH")
        return {"version": receipt["version"], "status": receipt["status"]}
    check(result, "fresh_install_from_candidate_archive", installed)
    binary_dir = layout["prefix"] / "bin"
    bound = {}
    def verified():
        bound["paths"], binding = verify_binding(binary_dir, manifest, digest)
        return {"binary_sha256": {a["binary"]: a["binary_sha256"] for a in binding["artifacts"]}}
    check(result, "installed_binaries_match_manifest", verified)
    binary = bound["paths"]["mike"]
    # mike's control socket path is capped at 103 bytes, so the config directory must be short; HOME stays in the output.
    config_dir = Path(tempfile.mkdtemp(prefix="mcf-", dir="/tmp")).resolve()
    config = config_dir / "config.toml"
    names = database_names(config)
    with reserved_ports(4) as (ports, reservations):
        for reservation in reservations:
            reservation.close()
    require(not any(port in FORBIDDEN_PORTS for port in ports), "CODE_FINDINGS_PORT_RESERVED")
    environment = server_environment(layout, binary_dir, claude, ports)
    started = False
    try:
        check(result, "docker_names_unique_to_this_home", lambda: require_names_unused(layout, environment, names))
        started = True
        check(result, "setup_docker_persistent", lambda: setup_docker(layout, binary, config, environment, ports))
        check(result, "database_resources_owned_by_this_installation", lambda: {
            kind: label_of(layout, environment, kind, names[kind]) == names["identity"] or require(False, "CODE_FINDINGS_DATABASE_NOT_OWNED")
            for kind in ("container", "volume")})
        check(result, "server_ready_and_owned", lambda: wait_server(config, ports[1], commit))
        check(result, "code_findings_enabled", lambda: enable_code_findings(layout, binary, config, environment, ports[1]))
        check(result, "repository_initialised_outside_temporary_paths", lambda: init_repository(layout, environment))
        session_phase(layout, claude, environment, ports, commit, result)
    finally:
        teardown(layout, binary, config, environment, names, started, result)
        shutil.rmtree(config_dir, ignore_errors=True)


def teardown(layout, binary, config, environment, names, started, result):
    """Stop the owned server and remove this run's database resources; a failure here is recorded, not raised."""
    if not started:
        return
    try:
        record = None
        try:
            record = identity_record(config)
        except (OSError, ValueError):
            pass
        if record and pid_alive(record["pid"]):
            stop_recorded(config, binary)
        result["teardown"] = remove_database(layout, binary, config, environment, names)
    except Exception as error:
        result["teardown"] = {"failed": type(error).__name__, "code": str(error) if isinstance(error, JourneyError) else None}
        result["state"] = "FAILED"


def summary(result):
    lines = [f"code findings journey: {result['state']} (qualified: False; AC01-AC27 NOT_RUN)"]
    lines += [f"  {item['state']:7} {item['id']}" for item in result["checks"]]
    if result.get("failure_code"):
        lines.append(f"  failure: {result['failure_code']}")
    stage = result.get("observed", {}).get("stage", {})
    if stage:
        lines.append(f"  code_findings stage duration_us: {stage.get('duration_us')}")
    return "\n".join(lines) + "\n"


def run_journey(candidate, output, claude):
    claude = validate_claude(claude)
    output = validate_output(output, candidate)
    result = new_result(None)
    result.update(runner="code-findings-journey", limits=list(LIMITS))
    try:
        with verified_inputs(Path(candidate)) as (snapshot, manifest):
            digest = sha256(snapshot / "manifest.json")
            result["binding"] = binding_for(manifest, digest)
            check(result, "code_findings_journey_hash_binding", lambda: {"candidate_verified": True, "manifest_sha256": digest})
            run_bound(make_layout(output / "run"), snapshot, manifest, digest, claude, result)
        if result["state"] != "FAILED":
            result["state"] = "PASSED_PARTIAL"
    except Exception as error:
        result["state"] = "FAILED"
        result["failure_type"] = type(error).__name__
        if isinstance(error, JourneyError):
            result["failure_code"] = str(error)
    private_write(output / "result.json", (json.dumps(result, indent=2, sort_keys=True, default=str) + "\n").encode())
    private_write(output / "summary.txt", summary(result).encode())
    return result


def main(argv=None):
    parser = argparse.ArgumentParser(prog="scripts/release-journey-code-findings", description=__doc__.splitlines()[0])
    parser.add_argument("--candidate", required=True, type=Path, help="candidate directory from scripts/release.sh")
    parser.add_argument("--output", required=True, type=Path,
                        help="new directory outside the checkout, the candidate and any temporary path the watcher skips")
    parser.add_argument("--real-claude", required=True, type=Path,
                        help="absolute path of the claude executable; CLAUDE_CODE_OAUTH_TOKEN must be in the environment")
    args = parser.parse_args(argv)
    result = run_journey(args.candidate, args.output, args.real_claude)
    sys.stdout.write(summary(result))
    return 0 if result["state"] == "PASSED_PARTIAL" else 1


if __name__ == "__main__":
    sys.exit(main())
