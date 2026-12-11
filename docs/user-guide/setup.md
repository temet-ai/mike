# Set mike up

Setup is the first thing you run after [installing mike](install.md). It checks your machine, asks where mike should keep history, connects Claude Code to mike and lets you choose which optional features are on. It changes nothing without showing the exact command first, and it never runs `sudo`: a command that needs administrator rights is printed for you to run.

If you use [Codex](codex.md#connect-codex), use a newer build than alpha.5. Set up PostgreSQL, start mike and choose a terminal backend, then follow the Codex launch guide. You can skip the **Claude Code** step when you do not use Claude Code.

Run it in a terminal:

```sh
mike setup
```

Setup needs a terminal. Without one it stops with a message that points you to `mike doctor`. The same checks and the commands that fix them are also in the browser at <http://localhost:9990/settings/setup>, where you can change the settings a browser can and copy the command for the rest.

## The steps

Setup shows one screen per step. Each lists what it found, then the choices that fit this machine, with the recommended one first. `⏎` runs the highlighted choice, and `f` leaves setup and keeps the answers so far. Run `mike setup <step>` to reopen it at one step: `database`, `service`, `claude`, `features`, `models`, `embeddings`, `rerank` or `terminal`.

| Step | What it settles |
|---|---|
| Welcome and machine | Whether setup should list the tools it can use on this machine. Review capture sensitivity and storage before continuing; see the limits below. |
| Database | Where history is kept. |
| Background service | Whether mike keeps running after you log out. |
| Claude Code | How Claude Code reaches mike, and what is registered in it. |
| Features | Which optional features are on. |
| Background models | Which model service mike's own workers use. |
| Search by meaning | Whether recall can match by meaning as well as by text. |
| Reranker | Whether search results are reordered by a small model that runs on a graphics card. |
| Terminal | Which terminal tool `mike spawn` and fleets use. |
| Ready | A summary, and shortcuts to start Claude Code, open the web UI or take the tour. |

You can skip most of these on the first run. Check the database/storage choice and Claude
Code routing, then verify a harmless request using the [quickstart](quickstart.md).
Completing setup alone does not prove that traffic was captured or durably stored.

Captured traffic can contain prompts, file contents, tool output and answers. Mike
forwards model requests to the client’s provider (Anthropic or OpenAI); optional features can send additional context to
configured providers. A configured database can also be on another machine. Do not read
older welcome-screen wording such as "every request and response in full" or "Nothing
is sent off this machine" as a guarantee. Capture depends on the route, size limits,
stream completion and storage availability; see [Privacy](privacy.md).

Session history needs a usable session id. Alpha.5 forwards ordinary proxy traffic
without one without capturing it; newer source containing PR #185 can persist it
separately in `requests.sessionless_requests`, not the Sessions timeline. An empty
Sessions page is not evidence that nothing was stored. See
[traffic without a session id](privacy.md#traffic-without-a-session-id) for version,
header-redaction and persistence limits.

## Choose where history is kept

For durable session history, mike uses PostgreSQL 19 with the `vector` extension.
Trial mode instead keeps session captures in memory. The Database step offers what fits
your machine:

| Choice | Pick it when | What happens |
|---|---|---|
| **Run PostgreSQL in Docker** | Docker is installed and you want history that lasts, with mike managing the database. | Starts a database in a container on your own machine only, keeps the data in a Docker volume and generates a password into mike's config file. |
| **Install PostgreSQL 19 and pgvector with Homebrew** | You are on a Mac with Homebrew. | Runs the Homebrew commands it shows, then creates the database. |
| **Install PostgreSQL with your package manager** | Neither of the above fits. | Prints the commands for this machine and runs none of them. Run them, then choose the next option with the URL they end with. |
| **Use a PostgreSQL I already run** | You have a server, local or remote. | Checks the URL you type and saves it only if the version, the extensions and the migrations pass. Capture data goes to that server; it is not necessarily kept on this machine. |
| **Keep captures in memory only** | You want a first look. | Nothing is stored between runs, and the web UI shows only what happened since mike started. |

If a database is already set, the first choice is **Keep the configured database**, which re-checks it.

To make the database choice without the screens:

```sh
mike setup --mode docker --accept-trial-loss
```

`--mode` takes `trial`, `docker` or `existing`. With `existing`, pass `--database-url-file` with the path of a file only you can read; mike never takes a password as an argument. `--port` sets the database port (default 6666). `--accept-trial-loss` is required every time, because switching storage can restart mike and lose captures that were only in memory.

To manage the Docker database yourself, `mike database check` validates the prerequisites without changing anything, `mike database provision` creates the container, and `mike database stop` stops it and keeps the data.

## Keep mike running

The Background service step installs mike as a login service, so the proxy and its forwarding sidecar start at login and restart after a crash. On Linux it writes two systemd user units; on macOS, two launchd agents. It refuses if something already answers on mike's ports.

```sh
mike service install
```

`mike service status` reads the state of both, and `mike service restart` restarts them. `mike service install --dry-run` shows what it would write. If you skip the service, `mike claude` starts mike by itself when it is down, and nothing keeps running after you log out.

## Connect Claude Code

The Claude Code step makes four choices, each skippable:

1. **Register mike-mcp.** Lets a Claude Code session query what mike captured. `mike mcp register` does the same; `mike mcp probe` checks it and `mike mcp unregister` removes it. See [MCP](mcp.md).
2. **Route.** *Through the forwarding sidecar* (recommended) sends Claude Code through the sidecar, so mike also captures the traffic of Claude's Remote Control. It needs a certificate authority file that `mike forward` creates the first time it starts. *Straight to the proxy* needs no certificate and captures model traffic only. Change it later with `mike claude-code route sidecar` or `mike claude-code route plain`. `mike claude` and the shell function both follow this choice.
3. **Folder trust.** Whether `mike claude` marks the folder as trusted before it starts. Off means Claude Code asks about each new folder itself. `mike claude-code trust on` and `trust off` change it.
4. **Mods and a shell function.** The [mods](mods.md) add panes and buttons inside Claude Code. The shell function, `cc` by default, starts Claude Code through mike from any folder. Setup writes it into your shell's startup file and replaces it in place if you run the step again.

Whichever you choose, `mike claude` starts Claude Code wired to mike.

## Choose features

The Features step offers three presets, and `mike features <preset>` applies one from the command line:

| Preset | What it turns on |
|---|---|
| `watch-only` | Restores feature toggles to their defaults and turns session-lessons delivery off. On a fresh configuration this captures without optional rewrites or background model calls; it is not a reset of all existing settings. |
| `recommended` | Watch only, plus recall, lessons and reminders. Post-alpha.5 builds with code-findings delivery also enable recording edits, scanning them and sending findings on the session's next request. This sends context to Anthropic and can prompt further work. See [Memory](memory.md) and [code findings](settings.md#choose-how-code-findings-reach-a-session). |
| `everything` | Every feature toggle, including those that send captured text to the configured model provider and those that rewrite requests and responses. The ones that call a model do nothing until their provider is available. |

The presets change feature toggles and the session-lessons switch; they do not reset every setting or remove your filter rules. On an existing installation, review the preview before applying one. In particular, `watch-only` is not a reset of separately configured embedding settings or, on builds after alpha.5, reranking settings. If mike is not running, the choice is saved and applied the next time it starts. [Settings](settings.md) lists the switches and defaults, and [Privacy](privacy.md) says what each sends and where.

## Models and search by meaning

Background models are what mike's own workers use for judging and for finding lessons. Choose "Use" plus a provider's name "for every job" for a provider the step found on your machine, set up an OpenRouter key, or leave the models alone. Features that need a model stay idle until one is set. Skip this step unless you turned those features on; [the judge](judge.md) and [steering](steering.md) say which need one.

Search by meaning lets recall match a request to lessons by meaning, not only by words. The step can pull a small embedding model into Ollama on your machine, point at another embedding server, or leave it off, in which case recall uses text matching. Skip it on a first run.

## Reranker

A reranker is a small model that reads the passages a search found and puts the most relevant first. It is optional and off on a fresh install; without it, searches keep the order search by meaning gives them. Skip it on a first run.

The Reranker step looks for an NVIDIA graphics card (it runs `nvidia-smi -L`) and for a systemd user session, then offers what fits:

- **Run the reranker on this machine.** Offered only when both are found, and recommended then. It downloads a reranking server (about 35 MB) and the `bge-reranker-v2-m3` model (about 640 MB) into `~/.local/share/mike`, skipping what is already there, and writes three systemd user units. The server starts on the first search and stops after 10 idle minutes, using about 1 GB of graphics memory while it runs. It listens on port 11435 on every interface of the machine, so other machines on your network can use it too. Setup then reranks three test passages to check the answer and turns reranking on.
- **Use the reranker on another machine.** Type the address of a reranking server you already run, such as one this step set up on a machine with a graphics card. Setup checks it with the same three passages and then turns reranking on. Search queries and passages are sent to that machine, so [Privacy](privacy.md) applies.
- **Leave reranking off.**

On a machine without an NVIDIA graphics card, such as a Mac, or without systemd, the step says so and does not offer to run the reranker there; "use the reranker on another machine" becomes the recommended choice. Leaving reranking off costs nothing but search order. `mike doctor` shows a `reranker` line: `ok` when reranking is off or the server answers, and `warn` with `fix: mike setup rerank` when it is on but does not answer. The settings page at <http://localhost:9990/settings/reranker> holds the same switches in the browser.

## Check the result

```sh
mike doctor
```

`mike doctor` lists each check as `ok`, `warn` or `FAIL`, and each line that is not `ok` ends with the setup step that fixes it, for example `fix: mike setup claude`. It exits with an error when a required check fails. `mike doctor --json` and `mike doctor --support-bundle` print a JSON summary of the installation instead, with values left out; use the support bundle to preview what you would attach to a bug report. Neither changes anything.

## When a step fails

| What you see | What to do |
|---|---|
| `FAIL database url`: persistence is on but no database URL is set | Run `mike setup database`, or choose **Keep captures in memory only**. |
| `FAIL inspect port`: nothing answers | mike is not running. Run `mike claude`, or install the service with `mike setup service`. |
| `warn mike-mcp in claude`: not registered | Run `mike setup claude`, or `mike mcp register`. |
| `warn claude route`: no route is chosen | Run `mike setup claude` and choose one. |
| `warn terminal backend`: none chosen | `mike spawn` and fleets are unavailable until you run `mike setup terminal`. |
| Setup says it needs a terminal | Run it in a terminal window, or use `mike doctor` and the commands it prints. |
| The Docker choice is missing | Docker is not installed or not running. Pick another database choice. |

[Troubleshooting](troubleshooting.md) covers the rest, and [Capture your first session](quickstart.md) is the next step.
