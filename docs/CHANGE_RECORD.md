---
title: The change record
status: active
created: 2026-10-05
updated: 2026-12-28
summary: One record of what happened in a checkout, with who made each change and the content before it, the five answers a session reads from it, the lines added to answers it already gets and to the start of a turn, the two toggles that switch it on, and what it does not see.
---

# The change record

## What it lets a session do

A session working in a checkout can ask, in one call, **what changed since it last looked**,
**where things stand**, **whose a file is**, **what it has changed itself and not yet
committed** and **the diff of a commit or of its own recorded changes**, without running
`git status`, `git log` or `git diff`. In a checkout shared by
several sessions git answers a different question from the one asked, because one working tree
and one index hold everybody's changes together. The record knows which session made each
change.

A session can also stop asking. With the second toggle on, a few lines of "since you last
looked" are added to answers a seat already gets and to the start of each turn, so what a seat
would have to remember to ask for arrives with its next answer.

## Both toggles are off

Nothing here runs until it is switched on at `/settings` (or
`PATCH /api/settings/features/<name>`); both ship off, so a deploy changes nothing.

| Toggle | When on |
|---|---|
| `change_record` | The watcher records file changes, commits and pushes, and the note, mail, check and brief handlers write an event. The answers read what was recorded. With it off `GET /api/changes` returns `{"recording": false, ...}`. |
| `change_record_tail` | The answers of `fleet_commit`, `fleet_check`, `write_session_note` and `send_session_message` carry `since_you_last_looked`, and the first request of a turn carries a reminder with the same lines. With it off they are byte for byte what they were. |

A third toggle, `client_serves_change_record_tail` (on by default), lets a client that asks
`POST /api/sessions/{id}/context` for a session's prompt context take the tail lines itself;
the proxy's reminder stage then stands aside for that session
(`change_record_tail_served_by_client` in the transformation manifest). It matters only when
`change_record_tail` is on.

With both off mike behaves as it did before the record existed. Nothing in the record is on the
path that stores a request, a response or a tool call as it passes: the record is fed by its own
workers and by the handlers that already write a note, a mail, a commit or a check.

## What is in the record

One row for each event, in `workspace.change_events` (columns in
[`SCHEMA.md`](SCHEMA.md#workspacechange_events)). Each row says when, what kind, which
checkout, which session and fleet task made it when that is known, which paths it concerns, a
one-line subject, and a detail payload. A change to a file also carries the id of the content
before and after, so the state before a change can be shown later, committed or not.

| Kind | What it is | Written by |
|---|---|---|
| `edit` | A file changed by an Edit, Write or MultiEdit call | The watcher, which names the author from the tool call |
| `shell_change` | A file changed some other way, usually from a shell command | The watcher |
| `commit` | A new commit on the branch, with its paths, sha and subject | The watcher, from the branch refs |
| `push` | A remote ref moved | The watcher, from the branch refs |
| `check` | A check or the gate finished, with the commit, the verdict and the failing files | `record_finished` in `launch/fleet/check_report.rs`, called for checks and by `launch/fleet/gate_queue.rs` for the gate |
| `verdict` | A note whose data carries a `verdict` | The note handler |
| `note` | Any other session note | The note handler |
| `mail` | A message between sessions | The mailbox handlers |
| `brief` | A brief note written or replaced | The briefs-as-notes writer (see [`LAUNCH_DOMAIN.md`](LAUNCH_DOMAIN.md)) |
| `task_state` | A fleet task changed state | Reserved in the schema; nothing writes it |

### The watcher

For every checkout in which a session made a request, or edited a file, in the last 30
minutes, mike runs a watcher. It is not limited to fleets. mike asks which checkouts are being
worked in when a change notice says the answer could have moved: a request from a session that
was not in the last answer, an edit tool call, a checkout location or a session's location
changing, or a listener reconnect. Requests of sessions already in the answer do not ask
again. It also asks when the oldest watched checkout's newest request turns 30 minutes old, and
stops that checkout's watcher then if nobody has worked there since. It starts one watcher for
each new checkout. A watcher that ended on its own is started again at the next answer. Without
a change feed it asks every 30 seconds.

- **File notifications.** The operating system tells the watcher a file changed (inotify here,
  FSEvents on the Mac). It waits about 300 ms to collect a burst, leaves out what git ignores
  and the `.git` folder's objects, and gives each changed path a blob id with
  `git hash-object -w`, which also stores the content.
- **Who.** The event is recorded at once with no author. A few seconds later the author is
  named: the session whose Edit, Write or MultiEdit call named that path in the half minute
  before, but only when no other session had an edit call or a shell command running then;
  failing that the one session that had a shell command running; failing that nobody, with the
  candidates listed in the event's detail. Naming runs in a task of its own (`watch/naming.rs`),
  so the watcher goes on recording while it works.
- **What git brought in.** A merge, pull, rebase, checkout or reset writes files that nobody edited
  there, and the watcher can see them minutes later. So before it looks at commands, the naming
  task reads the checkout's reflog for the 15 minutes before the change (`watch/author_git.rs`).
  When one of those moves brought exactly this version of the file, the author is the session
  whose command ran git in this checkout at that second, or nobody when a script outside any
  session did. The event's detail has the commit in `brought_by`, and no model is asked.
- **What the command wrote.** When several sessions had a command running, the lines the change
  added are looked for in their commands (`watch/author_text.rs`). The session whose command
  holds at least half of them, and at least twice as many as any other's, is the author. The
  detail then says `proven_by: command_text`.
- **When code cannot tell.** With the `change_author` decision point on, a change that two or more
  sessions could have made is stored with the author `unanswered` and a row in
  `workspace.change_author_questions`, which holds the change's own time window. One task for each
  mike (`watch/asker.rs`) looks at these rows every 15 seconds, from 30 seconds after the change:
  it tries by code once more, then asks the decision model, about one file at a time. Only a session with an edit or a
  command that overlaps the change is a candidate, and nothing is asked when none of those calls
  names the file or the checkout. An answer settles the change for good, also when it is "none of
  them". Without an answer the row stays, over a restart too, and is asked about again with the
  same time window: five minutes later when the model could not be reached, and after one, two,
  four minutes and so on up to an hour when the answer for this one file was refused, missing or
  too slow. A later look by code uses only what was true when the change was made: the calls in
  the time window, and the folder each session was in then. It leaves out who owns the file now
  and where the worktrees stand now. After three days, or as soon as the point is switched off,
  the author is stored as unknown.
- **After a restart or a failed query.** Until its looks by code are done, an event carries
  `naming` in its detail: how far back to look, the machine that recorded it, the sessions in or
  above the checkout by folder, and for a commit or push the repository's worktrees with the
  branch and commit each held, and the session a first look named because its fleet task owned the
  file. A watcher that starts takes up the events of the last day in its checkout that still carry
  it and that its own machine recorded, and judges them by those stored facts. A commit or push
  stored without its worktrees ends as unknown, and a file stored without its sessions goes by the
  folders they are in now. Only an event that still waits gets a new author. When a checkout is
  removed, its changes that still wait end as unknown. A look that failed is tried again five
  times.
- **Commits and pushes.** The watcher also watches the branch refs. A new commit is one event
  with the commit's paths, and a moved remote ref is one `push` event. Linked worktrees share
  their refs with the main checkout, so every watched checkout of the repository records the
  move, and each names the same author (`watch/author_ref.rs`). The author comes from
  the seat that mike has down for the commit (the fleet's `commit_landed` event, written before the
  branch moves; an older commit carries a `Fleet-Seat` line instead). Either way the detail says
  `author: fleet_seat_trailer`, which means that a fleet seat made it. For a push it is then the
  session whose git output reports the pushed commit (`d08fa2c..abc1234  main -> main`), with `proven_by: push_output` in the detail;
  because that output can come later, a push without it is looked at a second time, unless the push
  is more than 30 minutes old and no output can count any more. A session that
  only fetched the ref is never named. Failing that, it is the session whose running shell command ran
  a git command that moves that kind of ref (`commit`, `rebase`, `merge`, `pull`, `cherry-pick`,
  `reset` and the like for a branch; `push` for a remote ref). The folder git
  ran in is read from the command's `cd` and `git -C` (`watch/git_calls.rs`), else the session's
  folder. A command that ran git in the worktree holding the branch, or the worktree whose `HEAD`
  is the pushed commit, comes first. A command that said it ran git in another worktree, or
  outside the repository, is not counted. A remote ref also moves when a session fetches what
  somebody else pushed. So when another session ran `fetch`, `pull` or `remote` from an equally
  likely place, a push without such output has no author. The event's detail names the tool call
  (`named_by_tool_use_id`). When several sessions ran such a git command from equally likely
  places, the author stays unknown and they are listed as candidates. When no command ran one, a
  commit goes to the one session with a shell running, or the one whose command names the
  checkout, and a push has no author.
- **The backstop.** Notifications can be missed. Every 30 seconds the watcher compares one
  `git status --porcelain=v2 -z` with what it knows and records the difference. When
  notifications cannot start at all, it makes the same comparison every 2 seconds.
- **The fleet's own watcher.** With `change_record` on and a watcher running for the run's
  checkout, `launch/fleet/watch.rs` takes the fleet's tree changes from this feed instead of its
  own once-a-second `git status`, and writes the same `launch.tree_changes` rows. With the
  toggle off it is unchanged, so `list_fleet_changes` and `list_fleet_results` return what they
  always did.

### Notes, mail and checks

A note, a mail and a finished check each become one event whose paths are the files concerned.
Paths are worked out, never guessed: a note's `data.paths` and a mail's context items of kind
file and commit come first; a commit id in the text gives that commit's paths; a word with a
slash that is a tracked path in the checkout counts. When no path can be established the event
is written with fewer paths rather than invented ones. The writing happens after the answer has
gone out, so a note or a mail is never slower, and never fails, because of it.

## The five answers

One route, `GET /api/changes?view=changes|standing|whose|mine|diff` (and `tail` and `feed`, below), and one MCP tool,
`what_changed` (see [`MCP_BRIDGE.md`](MCP_BRIDGE.md)), in the default core profile.

- **`changes`**: what others changed since the caller's place (or since a named commit or time),
  for the caller's own paths, for the paths it has read, for named paths, or for everything.
  Each line says who, when, how (an edit, from the shell, a commit), the commit when
  committed, and the notes, mail and check verdicts on those paths. Asking moves the place.
  A named time, and the six hours of a first look, start at the first event of that time,
  however many came after it; an answer that does not hold them all says `more`.
- **`standing`**: for a fleet seat, its task and state, its own uncommitted paths, the head
  against the remote (how far ahead and behind), the latest check, and how many events wait past
  its place (counted up to 200), and the questions other seats have asked it that are still
  open. For a
  session outside a fleet, the other sessions working in the checkout with the paths each has
  uncommitted, and the five newest commits with who made each.
- **`whose`**: for a path, the task that owns it in a running fleet, who last changed it, and
  whether that change is committed.
- **`mine`**: what the caller itself changed and has not committed. Its own paths (an edit or a
  shell change by this session newer than the newest commit that names the path), each with the
  time of its last change; whether the project's check ran at a tree state after the caller's
  last change, however many changes others made since, and its verdict (the fleet's declared
  check, else the newest check recorded for the checkout); and the check and verdict events attached to those paths. It does not move the
  place. `fleet_commit` with no paths named commits every changed file of the task, and with them
  these paths when the record is on (the answer says `paths_from: record` when the record credits the
  session with a changed file, else `paths_from: task`); a change made by a shell command often has no
  recorded author, so the record alone does not decide what is committed; `fleet_report` uses the same check-after-last-change answer.

- **`diff`**: a unified diff, as `unified_diff`, `truncated`, `source` and `unavailable`
  (default 400 lines, at most 2000, set with `line_limit`). With `commit` (four or more hex
  digits) it is that commit's first-parent diff; with `path` it is the recorded blobs for that
  file since the caller's place; with neither it is the working-tree diff against `HEAD` of the
  caller's own uncommitted recorded paths (`api/changes/diff.rs`,
  `change_record/answers/diff.rs`). `since` and `paths` are refused.

### Each session's place

`workspace.change_places` holds, for each session and checkout, the id of the last event the
session was shown. "Since I last looked" is a range after that id in an indexed table. `changes`
and the lines below move the place; a second session asking gets its own rows, and asking again
gets none until something new is recorded.

### The lines added to other answers

With `change_record_tail` on, the answers of `fleet_commit`, `fleet_check`, `write_session_note`
and `send_session_message` carry `since_you_last_looked` (`fleet_check` only when it runs a check, not
a status read; `send_session_message` only when the sender is a fleet seat): at most twelve short lines of what
`changes` would say for the session's own paths (eleven changes, then one line saying more wait
when there are more), and nothing when nothing changed. A session's first look records its place
and adds no lines.

The first request of a turn of a session that has a git checkout carries the same lines as a
reminder headed `What others changed since you last looked:`, added to the end of the messages,
never to the system prompt. It is added once per turn, not on later requests of the turn, never
to a subagent's request, and not when there are no lines. A seat shown the lines by the reminder
is not shown them again by its next note or commit, because showing them moves the place. With
the toggle off the request is byte for byte what it was.

`GET /api/changes?view=tail&session=<id>&checkout=<root>` returns the same lines as
`{lines, tail: true}` and moves the place the same way, for a session's own tooling to show them
itself. Because the reminder and this view share the session's place, whichever shows the lines first
leaves nothing for the other, so a session that has both is shown each change once. With
`change_record_tail` off it returns `{lines: [], tail: false}` and moves nothing.

`GET /api/changes?view=feed&checkout=<root>` returns the 50 newest events in the checkout, newest
first and every author included (the caller's own, other sessions', and changes with no author
known, such as the person's own editor or shell). It never moves a place, so a pane can poll it
without taking lines from the reminder or `tail`. tether's `/changes` draws it in a pane
as a tree of the changed files, each with who last changed it, how, whether it is committed and
how long ago; picking a file shows its recorded history (`/changes` opens the pane).

A check or gate event names no session; its subject says which check, whether it passed and
at which commit, and its paths are the failing files.

## mike-code scans

With `code_scan` on (the default) and `change_record` on, each file change event is scanned
with ast-grep by the machine that recorded it, using the rules built into `crates/mike-code/rules/`
and the checkout's own rules. A built-in rule holds in any repository; one project's style
(comments, file length, naming) belongs in that project's rules. mike's own are in `code-rules/`.

- **Languages.** Rust, TypeScript/TSX (`.js` and `.jsx` too), Bash (and extensionless scripts
  by shebang), Python, Go, C, C++, Java, Kotlin, Lua, Ruby, Swift, Elixir and Zig. OCaml, Gleam,
  Nim and Svelte have no grammar and are skipped as `no_grammar`.
- **Project rules.** ast-grep rule files in the directories `sgconfig.yml` names under
  `ruleDirs`, and in `.mike/code-rules/`, at the checkout root (YAML, recursive, at most 200 files
  and 1 MB). They are checked every 30 s and reloaded when a file changes. A rule with a
  built-in rule's id replaces it. A file that does not parse leaves the built-in rules running
  and is reported under `project_rules[].error` in `GET /api/code-findings`.
- **Deletions** are not scanned: one update per batch marks the deleted paths' open findings
  `superseded`.

- `workspace.code_scans` holds one row per event, kept whether or not it found anything: the
  language, the rule set version, how many rules ran, the bytes, the scan time in microseconds,
  the findings before and after the change, how many the change added and how many it fixed,
  or `skipped` (`no_grammar`, `too_large` over 256 KB, `not_utf8`, `deleted`) or `error`.
- `workspace.code_findings` holds one row per finding the change added (only what the change
  added: a file's older findings are not repeated). Its session is the change event's session.
  `rule_source` is `builtin` or `project`. `outcome` is `open`, `fixed` (a later scan of the
  file no longer has it), `fixed_by_other` (that later change was another session's),
  `kept` or `not_mine` (the session answered with `mike findings` and the answer was
  accepted, see `code_scan/answer.rs`; or a comment `mike-keep: <rule> <reason>` of at least five
  words sits on the flagged line or the line above it, see `mike-code/src/keep.rs`: the finding is
  stored as `kept` with that reason and is never sent, in every checkout the line reaches; an
  error-level finding is never kept by a comment), `ignored` (the session was told and the finding was still there when the path was
  committed, or 30 minutes after it was told; a later fix still moves it to `fixed`) or
  `superseded` (the file was deleted). `reply` holds the text of the session's answer on the request that
  delivered the finding, a minute after delivery, when that request is the session's own turn
  (or a subagent's); a side call such as a status summary leaves it empty. The answer may be
  about something else: it is what the session said next, not a verdict on the rule.
- With `code_findings` on, the stage of that name adds one note to the session's next request,
  tool loops included: its open warnings and errors from the last hour, grouped by file and rule
  (eight groups, then a count). It waits until nothing was added for 20 s, and a session gets at
  most one note in five minutes. Nothing is pushed and no session is woken. Hints are recorded
  and never delivered. A finding on a change that waited for its author is added within a day of
  the author being stored, however long ago the change was, while the checkout is watched and the
  session has not ended.
- `mike findings keep` stores nothing when the reason could not be judged because the decision
  model gave no answer: the finding stays open, the command exits 1 and tells the session to give the same
  answer again later. An answer the model declines to judge counts as refused, so the third one goes
  to the operator. With the `code_finding_keep` point off the finding waits for the operator.
- **Code git brought in.** A finding already present in a version of the file that was committed
  outside this worktree (a merge, rebase, pull or checkout) is not the session's and is not
  recorded. Commits made here are told apart by the worktree's `HEAD` reflog.
- `GET /api/code-findings?hours=24&session=<uuid>&limit=200` returns whether scanning,
  and delivering are on, the grammars, the built-in rule catalogue (each rule's
  language, severity and the lesson or instruction it replaces), each checkout's project rules
  and load error, the watched checkouts, the session's counts when `session` is given, the
  summary (scans, skipped, failed, added, fixed, median and longest scan), per-rule counts
  (found, told, pushed, fixed, fixed after told, fixed untold, fixed by another session,
  ignored, open, median seconds from found to told) and the findings.

The scan starts at the newest event when it first sees a checkout; nothing earlier is scanned.

## What is not recorded

- A change made by something that does not pass through mike (the operator's editor, a
  background job) is seen by the backstop and has no author.
- When two sessions' shell commands overlap, a change between them cannot be given to one; the
  event has no author and lists the candidates.
- A shell command with no captured result counts as still running only while its session is
  alive (it made a request after the call began and within five minutes of the change) or the
  call is younger than its own timeout (the call's timeout, else 120 seconds, at most 600
  seconds). A session that died in the middle of a command is therefore not named as the author
  of a later change.
- An edit proven by the file's content is still left without an author, with both sessions
  listed, when another session's shell ran in the same window and the content after the change
  is not exactly what the edit alone would give.
- A file change left without an author is named again once, 30 seconds later, so an edit row
  stored late still names its seat.
- The decision model is asked about a change only when the facts are new. A question whose facts
  equal those of one answered in the last five minutes, in the second look or in another change
  of the same file, takes that answer and makes no call. Only an answer from the same model in
  the same mode counts.
- Nothing before the toggle was switched on: the record starts empty.
- The record is a rolling account of work, not a copy of the repository. It keeps the ids of
  contents git stored; it does not replace git.
