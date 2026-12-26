# Find your work by project

mike groups every captured session under the folder it ran in, and calls that folder a
project. Projects let you answer "what has Claude been doing in this codebase?" without
scrolling through every session. This page covers the project list, one project's page, the
map of its sessions, the Fleet canvas, and searching what mike has kept for a project. It
does not change anything Claude sends; those controls live under [Memory](memory.md),
[Steering](steering.md) and [Filters](filters.md).

Open **Projects** in the menu, or go to `/projects`. The Fleet canvas is **Fleet** in the
menu, or `/fleet`.

![The Projects page with the docs project open](images/projects.png)

This is a [fictional example](quickstart.md). The `docs` session, its folder
`~/projects/site` and its correction come from the guide's example, not from real work.

## Follow the example project

Continue the example: a session named `docs` has been working in `~/projects/site` and you
corrected it with "Put Homebrew first on the install page." You want everything mike has
kept about that folder in one place.

1. Open **Projects**. Find `site` in the list. If you have many projects, type in **Search
   projects**; it matches a name or a path.
2. Select the row to expand it. The row shows its **Sessions** and **Session map** and any
   mail between its sessions. The row's **Edit project** button renames the project.
3. Select **Open the project** to leave the list and open the project's own page at
   `/projects/<path>`.
4. On the project page, type `Homebrew` in **Search project knowledge** and press Enter. The
   correction appears as a lesson, if you kept one, next to any project notes and earlier
   turns that mention it. Select a result to read the whole source in a drawer.

You should see the `docs` session listed under **Sessions** and, once its correction has been
kept, under **Project memory**.

## The project list

The list shows every project that has at least one captured session or request. A line under
the list says how many empty projects are hidden.

| What you see | What it means |
|---|---|
| Folder rows | Projects whose paths share a parent folder are grouped under that folder. Select a folder to collapse it. |
| **Pinned** | Projects you pinned. Drag one, or press the up and down arrow keys on its handle, to reorder them. Unpin a project from its row. |
| Unclassified | Projects whose path is a placeholder rather than a real folder. They sit apart from the folder tree. |
| **Edit project** | Rename the project, or say which project it belongs to. |

Every page calls a project by the name you gave it, or by its folder when you gave it none. A
project that covers several folders has a name of its own. Sessions in your home folder belong
to the machine: that project is called **This machine**, or by the name of the other machine.
When two projects have the same name, the folder is shown beside it.

To merge two folders that are really one project, open **Edit project**, use **Belongs to**
and choose the other project. mike suggests likely matches and marks them **Suggested**. To
split one off, choose **Create a new project** and name it. To undo a merge, edit the
project again and choose **Its own project**.

**Possible duplicates** above the list names projects that mike takes for one. Choose **Merge** or
**Different projects**. The card can also say that pairs of projects are kept back for a
[blind check](decisions.md), in which you judge a pair without seeing what mike makes of it. **Show them
anyway** lists what mike suggests about them. After that, none of the pairs kept back at that moment can
be used for a blind check, in any project and on any machine, and this cannot be undone.

The search is only about project names and paths. To search what was said inside sessions,
use the search on [Sessions](reading-sessions.md).

## One project's page

The project page collects what mike has for one folder:

| Section | What it shows |
|---|---|
| Vitals | Session and request counts, first and last seen, and whether it is pinned. |
| **Session map** | The project's sessions placed by how similar they are, around the project's centre. Select the open-graph button for a full-size map, and **Similar projects** to jump to neighbours. |
| **Project knowledge** | A search box over the project's kept documents, lessons, session notes and captured turns. |
| Comms | Mail sent between the project's sessions. |
| Time spent | How long sessions in the project have run. |
| **Sessions** | Its sessions. Shows the last 7 days by default; choose **All time** for older ones. The search matches a session title or a full session id, not what was said in it. |
| **Launches** | Every attempt to start a Claude Code session in this folder with `mike spawn`, with the outcome and the arguments used. See [Sessions](sessions.md). |
| **Project memory** | The lessons, recently corrected turns and recently shipped turns a fresh session in this project is given. **View in memory** opens [Memory](memory.md). |

The Session map needs embeddings. With none yet, it says **No session map available for this
project yet.** or **No embedded sessions for this project yet.** Embeddings are produced in
the background, so give a new project some time, and check **Embedding** under
[Settings](settings.md) if the map stays empty.

## Search what mike kept for a project

Project knowledge is search, not generation. It looks across what mike has retained for the
project: documents mike collected, lessons, notebook entries from sessions, and captured
turns. Type words or a phrase and press Enter. Matches by meaning and by wording both count,
and a result shown does not mean it is true or still current.

Select a result to read the full source. If an older revision of a document is shown, the
drawer says **historical revision**. If nothing matches, the panel says **No current project
knowledge matches this query.**

Searching only reads; nothing is sent to Anthropic by this panel. Whether a session is
*given* project knowledge, lessons or reminders is a separate setting, described on
[Memory](memory.md). What leaves your machine is on [Privacy](privacy.md).

## Watch a project's sessions on the Fleet canvas

The Fleet canvas draws one project's sessions as a graph: who is working, what they are
working on, and who has written to whom. It is most useful when several sessions work on one
goal; [Fleets](fleets/README.md) explains how to start and close a group of sessions on purpose.
A single session still appears here.

![The Fleet canvas showing a project's sessions and the messages between them](images/fleet.png)

1. Open **Fleet**. Pick a project in **project**. If a project is already chosen, **View
   project page** takes you to its page.
2. Pick a **window**: 24h, 72h, 7d or 30d. Only sessions active in that window show.
3. Choose a view: **Relationships** draws sessions as a graph with lines for mail and
   dispatches; **Board** lists them as rows; **Notebook** shows the project's session notes
   with filters for role, kind, status, tag and text. Relationships needs at least two
   connected sessions; with fewer, mike shows the Board.
4. Select a session. The panel on the right shows its model, folder, what it is **Working on
   now**, **Recent activity**, **Quality**, **Files** and **Connections**.
5. Type in **find** to jump to a session by name.

The page refreshes by itself every twenty seconds and whenever a session changes.

If there is nothing to show, the page says why:

| Message | What to do |
|---|---|
| **No projects captured yet** | Run Claude Code through mike and send a prompt; see [Quickstart](quickstart.md). |
| **No sessions in this project's fleet** | Nothing happened in the chosen window. Widen it. |
| **No active fleet activity in this window** | The sessions have no declared role, no mail between them and have been quiet. They count as history. Open them from [Sessions](reading-sessions.md). |

## Check project identity across machines

One logical project can have several registered checkout locations. For example, the same
fictional `site` project might live in different home directories on Linux and a Mac. A matching folder name alone does not establish that
these are the same project. Use the registered project UUID and inspect its locations.

From a session with [MCP](mcp.md), ask:

> Call list_project_locations without changing anything. Find the project whose registered
> locations match this checkout. Show its project UUID, machine names and root paths. If
> more than one project could fit, stop rather than choosing the first.

The response counts hidden scratch projects and index locations; use `include_all: true`
when the relevant location is hidden. This option also exists in alpha.5. The list does not
prove that every expected capture was indexed.

Then search using the verified UUID rather than a guessed folder name. Use a phrase you
know occurs in that project's captured history, such as `Homebrew` from the guide. Read
the returned source and check the session, date and checkout before using it as evidence.
If the registered location is wrong or absent, review the project assignment first. Do not
merge projects or register a replacement location just to make a search error disappear.

## Check a repository nested inside a registered folder

[Issue #381](https://github.com/temet-ai/mike/issues/381) reports a separate Git repository
inside a registered parent folder being assigned to the parent's project. In source checked
at `dfb064e2` on 18 November 2026, initial host binding still tries the longest containing
registered root on that machine before Git-repository discovery. A containing registration
can therefore win even when the session is inside a different repository. This is a
source-verified limitation, not an independent reproduction of the reported sessions or
confirmation that a proposed fix is installed.

Diagnose without changing registrations:

1. On the machine actually running the affected session, record the session UUID, working
   directory and running Mike version. From that working directory, run these read-only
   commands:

   ```sh
   pwd -P
   git rev-parse --show-toplevel
   git rev-parse --git-common-dir
   git remote get-url origin
   ```

   No `origin` is a valid result for some repositories. In a Git worktree, the checkout root
   and common Git directory describe different things; preserve both rather than deciding
   that every different path is a new project. Remote URLs can contain credentials: redact
   them before sharing the output.
2. Use `list_project_locations` (with `include_all: true` if necessary) and compare the
   **machine UUID/name**, registered root and project UUID with that checkout. Look for a
   registered ancestor, not only an exact root match. A path on your investigator's machine
   is not evidence about the same-looking path on the session's machine.
3. Compare the session's recorded project and location with those candidates. A parent-root
   match explains a possible binding path; it does not establish that the parent is the
   intended project or that every result attributed to it belongs to the nested repository.

Do not register another location, merge projects or edit database rows just to force a
match. Registration and reassignment are separate operations: current source can reject
moving a session already bound to another project's location, leaving its binding unchanged.
Do not assume restarting or registering the child retroactively repairs earlier sessions.
If a location is deliberately registered later, supply the verified owning `machine_uuid`
rather than relying on a caller's host default. This is not a repair procedure for existing
misbindings. Preserve the redacted identities and report the mismatch before relying on
project-scoped search or memory.

## If project search is ambiguous or unrelated

[Issue 191](https://github.com/temet-ai/mike/issues/191) reports a merged checkout resolving
to its old project row. Source inspection on 13 November 2026 confirms that the resolver
in current `main` still accepts exact UUID and path matches without following the merge
target. Alpha.5's older resolver also lacks that redirect, although its ambiguity message
does not list named candidates. The reported searches have not been independently
reproduced for this guide; this is a known limitation to check, not a diagnosis of every
empty result.

1. If a path returns `409` or an ambiguous-project error, do not automatically take the first
   suggested UUID. Compare the candidates with `list_project_locations`, which lists live,
   unmerged projects, and identify the intended project's registered checkout.
2. Repeat the search with that verified live UUID. Check a known session or document from
   the project, not just that the request returned successfully.
3. On builds after alpha.5, inspect each result's provenance. `provenance.outside_project:
   true` means the item came from the pool outside any project. Reranked searches can include
   that pool when configured to do so; it does not mean the item belongs to the requested
   project or that mike searched every other named project. If all results are outside the
   project, treat project coverage as unverified and recheck its identity.
4. Read the cited source with `read_project_knowledge`. On newer builds, `provenance.written_by:
   "machine"` identifies tool- or session-written material, not the machine that ran the
   checkout. It is not an operator decision merely because search found it. Later results
   may be pointers rather than full text; follow their `reference` before quoting them.

Alpha.5 does not expose the newer outside-project provenance and compact result shapes.
Use its returned source and session details instead; a missing field is not a clean bill
of health. If identity remains unclear, stop relying on the result and
[report the problem](troubleshooting.md#report-a-problem) with your version and a redacted
selector/error. Do not post captured text or change database merge rows by hand.

## When something looks wrong

| What you see | What to do |
|---|---|
| **Couldn't load projects** | mike's inspect service is not reachable. Run `mike doctor`, and see [Troubleshooting](troubleshooting.md). |
| **Project not found** | The path was renamed, or its sessions aged out. Go back to **Projects**. |
| **No projects captured yet** | Nothing has been captured. Start a session through mike. |
| A project is missing from the list | Projects with no sessions or requests are hidden; the note under the list counts them. |
