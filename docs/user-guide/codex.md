# Codex sessions

mike captures OpenAI Codex requests and responses routed through its proxy. Eligible requests can also receive pending Mike mail and context. Codex sessions appear beside Claude Code sessions in the browser. This path requires a newer build from `main`; it is not available in alpha.5.

Codex sends its model traffic through mike to OpenAI. Captures go to mike’s configured PostgreSQL database, which can be local or remote.

## What mike sees

For a Codex session routed through mike, capture includes:

- Complete request and response content, including prompts, answers, tool calls and tool results present in that traffic.
- Which model answered and how many tokens it used.
- Separate request occurrences and child-session identities, with repeated content sharing storage.

Open a session and use its capture list to read or download a request or response. Content is loaded when opened. Interrupted responses are labelled, and captured content is not discarded because a metadata parser cannot interpret it.

Capture has no new automatic expiry or storage quota. Repeated content is referenced instead of copied. A brief submitted through the launcher is also retained in its launch record.

## Connect Codex

Before you start, [verify that your mike build supports Codex](install.md#choose-your-client-first). Do not follow the alpha.5 package instructions. Install and sign in to the Codex CLI. Start mike with a reachable PostgreSQL database; the managed launcher needs a durable launch record and will refuse memory-only trial storage. Choose a [terminal backend](sessions.md#choose-a-terminal-first). You do not need to register Claude Code or turn on a Codex capture switch.

Route Codex through mike once, from a mike source checkout with mike running:

```sh
scripts/codex-hooks/install --codex-home ~/.codex --proxy-only --route
```

This adds one line to `~/.codex/config.toml`, `openai_base_url = "http://127.0.0.1:9987/codex"`.
It also adds mike's MCP server when Codex doesn't have it, and removes hooks an older mike installed.
From then on, start Codex as you always do: `codex`, `codex exec` in a script or service, or the
desktop app. Restart any Codex that is already open. If you have set another address there, the
installer keeps it and says so.

The address is mike's sidecar. While mike is down, it sends Codex's requests straight to OpenAI, so
Codex keeps working and those requests are not captured. To undo the change, run the installer with
`--unroute` in place of `--proxy-only --route`.

You can also open a Codex terminal through mike:

```sh
mike spawn open /path/to/project --runtime codex
```

This prepares Mike MCP, removes Mike-owned hooks, and launches Codex through
mike's proxy. It preserves your Codex approval and sandbox settings.

The `spawn_session` tool accepts `runtime: "codex"` and an optional `args` array.
Claude remains the default when runtime is omitted. Codex uses the same terminal
backend as Claude, including Herdr and Herdr-core. You do not need to choose a
different backend to change runtime. Warm templates and forks still require Claude.
Operator telemetry is preserved. The older Mike-installed exporter is disabled;
session identity comes from the proxy.

The launch returns Mike's session ID. Its proxy URL binds the native Codex
thread to that same ID when model traffic arrives. Opening a terminal does not confirm that the
initial prompt was answered. Codex has no Claude Remote Control channel, so the
launcher does not wait for one.

If you need capture, check it before sending the real task: [verify the prompt and reply in
Sessions](#check-capture).

Capture and session identity do not require hook installation or hook trust.
Unrelated hooks and native Codex approval settings remain yours. The proxy is the
capture and injection boundary.

## Lessons

In builds that contain [PR #1076](https://github.com/temet-ai/mike/pull/1076), a Codex session can get
the project's [lessons](memory.md). Switch on both **Inject lessons** and **Lessons delivered by the mike
mod** (`mod_lesson_delivery`) at <http://localhost:9990/settings>. The second is named after the Claude
Code mod, but Codex needs it too. With **Recall from project memory** on, mike also names up to three
memory topics that fit the prompt.

When you send a prompt, mike looks for lessons that fit it and adds them to the request. This takes at
most three seconds; after that the prompt goes on without them. Requests in the middle of a turn do not
wait. mike does not give a lesson again while the session still has it.

Codex can use the same two tags as Claude in an answer:

- `<mem:update topic="…" kind="correction">…</mem:update>` stores a lesson, when the **Harvester**
  switch is on.
- `<mem:recall topic="…"/>` asks for the lessons of a topic, when **Recall from project memory** is on.
  They come with your next prompt.

mike reads both tags only from the last reply of a turn.

A Codex subagent gets no lessons.

## Turn labels

With the [judge](judge.md) on, mike labels the turns of a Codex session as well. A prompt sent with
`codex exec` is recorded as written by a program.

## Mail and context

Codex can send mail with `send_session_message` without supplying `from`.
Mike identifies the caller from the Codex thread and uses its Mike session ID.
Child sessions have their own sender identity. An explicit sender that disagrees
with the calling session is refused.

Mike adds pending mail and reminders to eligible model requests as external context.
The session view retains both the original request and the outgoing request so you
can inspect what Mike added. Peer content does not grant operator approval or change
Codex permissions.

For an open Codex session launched through Mike, a native queue notice can wake the
idle terminal. The proxy delivers the actual mail on its next request. The notice
contains no peer message body. A queued notice, delivered mail and acknowledged mail
are separate states: Mike records delivery against the captured outgoing request,
and the recipient explicitly acknowledges the message after handling it.

If the native notice fails, mail remains pending for the next model request. Older
Codex versions without native queue support still receive mail on an eligible request.

## Check capture

Run `mike doctor` to check that mike is available and Codex is routed through it. In a Codex session, send a harmless prompt, such as `Reply with CAPTURE OK without reading any files`. Open <http://localhost:9990>, find the session under **Sessions**, and open its capture list. Verify the prompt and reply there, including the exchange’s completion status. A launch ID or a successful Codex reply alone is not evidence that the exchange was saved.

If you're checking capture across machines, use **Sessions** on a Mike instance
connected to the same capture database. By default, Ask Kit questions that name
Codex read the transcripts available on the machine running its sessions reader,
not the Mike kit's shared capture. A missing Ask Kit result does not mean Mike
missed the exchange. The Mike kit provides
[all-machine history for Claude Code](https://github.com/temet-ai/ask-kit-mike/blob/25aea73ce1078b37aa0d9d22c0eca9aaaaba5c0b/ask-kit.toml#L53-L65).

For compressed requests, Mike keeps the complete decoded payload and the original
headers. It forwards the original bytes when no context is added; when Mike adds
context, the outgoing decoded JSON is captured separately. If decoding fails, it
retains the encoded data and records the failure. Unknown fields and events remain
in the captured body. Binary content can be downloaded.

Only traffic sent through the proxy is captured. Local tool results appear when
Codex includes them in a model request; local work that produces no model traffic
is not visible through this route.

## When it does not work

| What you see | What to do |
|---|---|
| The session has no captures | Check that mike is running and that `~/.codex/config.toml` sets `openai_base_url` to `http://127.0.0.1:9987/codex`. Restart Codex, then send a prompt. |
| Codex cannot connect to `127.0.0.1:9987` | The sidecar is not running. Start mike, or run the installer with `--unroute` to use Codex without it. |
| Mail cannot resolve the Codex thread to a Mike session | Check that model traffic goes through Mike and that captures appear. After updating Mike MCP, reconnect that server or start a new session. |
| No lessons in a Codex session | Switch on **Inject lessons** and **Lessons delivered by the mike mod**, then send a prompt that fits a stored lesson. The outgoing request in the session's capture list shows what mike added. |
| A body is marked interrupted | The connection ended before the complete body arrived; the received bytes are retained. |
| A body downloads instead of displaying text | It contains binary or encoded data; the download preserves it. |

[Privacy](privacy.md) says what mike stores, and [Troubleshooting](troubleshooting.md) covers the rest.
