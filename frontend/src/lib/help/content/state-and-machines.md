## Where to find it

The session panel is on every session's page, in the panel list just above **What mike delivered**: open **What the session holds now**. The Machines page is **Machines** in the left navigation, in the System group. Each project page has a **Locations** section at the top of its panels.

## What the session holds now

The panel reads the state mike keeps for the session, the same state the proxy, the judges and lesson delivery act on. It opens collapsed and loads when you open it. **Reload** reads it again.

- **Session** shows the lifecycle (active, open, idle or ended), the kind and the rule that set it, the client, model and permission mode, the machine and the folder, and how the folder was found.
- **Context** shows which context the session is in. A compaction or `/clear` starts a new one, and everything below is about the current context only.
- **Held in this context** lists the blocks mike put in front of the model, by source and who carried them: mike's proxy, the client, or already in context. A block marked _missed_ was meant to be sent and was not. _Repeats_ counts blocks sent again while the context already held them. It also lists the lessons held, the client stages and the memos.
- **Mike's calls, last 24 hours** shows the model calls made for this session against the daily cap, the steers sent, and when each judge last ran.

## Machines

Every machine that runs mike writes a heartbeat each minute, and the page lists them with their state. The table repaints every 30 seconds; a machine that appears later is listed when you press **Reload**.

- **Up** comes from the heartbeat. A machine on an older build has none, so it shows _by lease_ or _by recent calls_ instead.
- **Build** shows the version and the commit. The version is highlighted when the build differs from the one most machines run.
- **Capabilities** counts the providers, command-line tools, keys, endpoints and settings the machine checked. Click a machine to see each one, failed first, with the reason and when it began.
- **Sidecar** is the process that carries sessions to mike on that machine.

An address such as `/machines#mac` opens that machine's row.

## Project locations

A project lives in one folder per machine. The **Locations** section lists each folder, its default branch, the sessions placed there in the last 30 days (live ones in brackets) and its instruction files. Click a machine to list the files. A folder that no longer exists is listed after the live ones as _gone_.

**Check commands** are the test, build and lint commands for the project, and whether you or a fleet set them. **Where sessions were placed** shows, for each machine, how many sessions were placed in a folder and why the rest were not.

## When something is missing

- A session with no state shows _mike has no state for this session_. The session is not in mike's database on this machine yet.
- _Couldn't load machines_ means the inspect API on port 9989 did not answer. Check that mike is running, then press **Reload**.
