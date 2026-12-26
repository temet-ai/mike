<h1 align="center"><img src="docs/assets/mike-badge.png" alt="mike" width="240"></h1>

<p align="center">
  <a href="https://github.com/temet-ai/mike/releases"><img alt="Latest release" src="https://img.shields.io/github/v/release/temet-ai/mike?include_prereleases&amp;label=release&amp;color=eb300a&amp;labelColor=071c1e"></a>
  <img alt="Linux x86_64, Linux ARM64 and Apple Silicon macOS" src="https://img.shields.io/badge/platform-Linux%20%7C%20macOS-eb300a?labelColor=071c1e">
  <a href="./LICENSE"><img alt="MIT licence" src="https://img.shields.io/badge/license-MIT-eb300a?labelColor=071c1e"></a>
</p>

<p align="center">
  <a href="#try-it">Try it</a> ·
  <a href="https://temet.ai/docs/mike/">User guide</a> ·
  <a href="#how-it-works">How it works</a> ·
  <a href="docs/user-guide/privacy.md">Privacy</a> ·
  <a href="https://github.com/temet-ai/mike/releases">Releases</a>
</p>

mike captures and inspects sessions from Claude Code and OpenAI Codex. Route a session through mike to read its prompts, tool calls and replies in your browser, search earlier work, and see what context mike added.

**Status:** alpha, for Linux x86_64, Linux ARM64 and Apple Silicon macOS. The [published alpha.5 release](https://github.com/temet-ai/mike/releases/tag/v0.1.0-alpha.5) supports Claude Code. The Codex session workflow below requires a newer build from `main`; it is not in the alpha.5 binaries.

![A captured session in mike: the system prompt, the prompt you typed, and each tool call with its result](docs/user-guide/images/session-timeline.png)

## What you can do with it

- **Read captured turns.** The system prompt, the messages, the tool results and the streamed answer, grouped by session and live as they happen.
- **See what changed before it left.** If a feature you turned on rewrites a request, the original and what was sent are shown side by side.
- **Search history from a session.** The `mike-mcp` companion gives Claude Code and [connected Codex sessions](docs/user-guide/codex.md) tools to search earlier work.
- **Keep a correction.** Record it as a [lesson](docs/user-guide/memory.md) so later eligible sessions in that project can receive it.
- **Spot weak answers.** Local pattern checks [flag](docs/user-guide/flagged-responses.md) unbacked claims, blame-shifting and avoided work beside the response.
- **Watch and steer.** Optional [steerers](docs/user-guide/steering.md) notice a session drifting from its goal, [filter rules](docs/user-guide/filters.md) rewrite the system prompt, and [fleets](docs/user-guide/fleets/README.md) run several sessions towards one goal.

mike forwards session traffic to the client’s upstream service: Anthropic for Claude Code and OpenAI for Codex. Some features are specific to a client; for example, [Claude Code’s sidecar, mods and prompt-rewrite workflow](docs/user-guide/setup.md#connect-claude-code) are not Codex setup steps. Durable captures go to the configured PostgreSQL server, which may be local or remote; trial session history stays in memory. Optional features can send additional context to configured services. [Privacy](docs/user-guide/privacy.md) lists what each one stores and sends.

## Try it

Before running setup, review [the local access boundary](#before-you-run-it) and
[Privacy](docs/user-guide/privacy.md): captures can contain code, prompts, tool output and
secrets, and are not a guaranteed complete traffic archive. Capture depends on routing,
size limits, stream completion and storage availability. Newer source can store ordinary
proxy traffic without a usable session id separately from session history; alpha.5
forwards that traffic without capturing it. An empty Sessions page does not prove that
nothing was stored. See [sessionless capture limits](docs/user-guide/privacy.md#traffic-without-a-session-id).

### Claude Code

Homebrew works on macOS and Linux. On Linux, mike needs glibc 2.35 or newer. [Other alpha.5 installation methods](docs/user-guide/install.md#choose-one-installation-method) cover mise and archives.

```bash
brew install temet-ai/mike/mike temet-ai/mike/mike-mcp

mike setup    # where to keep history, and which features to turn on
mike claude   # starts mike if needed, then Claude Code routed through it
```

At setup, keep captures in memory for a first look, or choose a PostgreSQL database to keep your history; mike can run one for you in Docker. The **Watch only** preset restores feature-toggle defaults and turns session-lessons delivery off; it does not reset every existing setting or remove filter rules. Review [preset scope](docs/user-guide/setup.md#choose-features) and effective settings on an existing installation.

Then open <http://localhost:9990>. Find your session under **Sessions** and verify its request and answer. [Capture your first Claude Code session](docs/user-guide/quickstart.md) walks through it.

### OpenAI Codex

Skip the alpha.5 package commands above. [Check your build](docs/user-guide/install.md#choose-your-client-first) first. Once you have a compatible build from `main`, sign in to the Codex CLI, run mike with PostgreSQL configured, and choose a [terminal backend](docs/user-guide/sessions.md#choose-a-terminal-first). Then launch a fresh session:

```sh
mike spawn open /path/to/project --runtime codex
```

This preserves your Codex approval and sandbox settings. To capture every Codex session on the machine, however it is started, [route Codex through mike](docs/user-guide/codex.md#connect-codex) once. Send one harmless prompt and look for its request and reply in **Sessions**. A terminal opening or a model answering does not prove capture. The [Codex guide](docs/user-guide/codex.md) covers setup and verification.

[Antigravity](docs/CONFIGURATION.md#running-a-worker-on-antigravity-instead-of-openrouter) is an optional background model provider on `main`, not a supported session capture client.

## A look around

<table>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/user-guide/images/request.png"><img src="docs/user-guide/images/request.png" alt="A request shown as the original and as sent, side by side, with the difference marked"></a>
      <br><strong>Original and sent, side by side</strong>
    </td>
    <td width="50%" valign="top">
      <a href="docs/user-guide/images/flagged-response.png"><img src="docs/user-guide/images/flagged-response.png" alt="Flagged responses grouped by check and category, each linked to its session and turn"></a>
      <br><strong>Weak answers flagged, with the turn they came from</strong>
    </td>
  </tr>
  <tr>
    <td width="50%" valign="top">
      <a href="docs/user-guide/images/sessions.png"><img src="docs/user-guide/images/sessions.png" alt="The Sessions page: search, sessions grouped by project, and the time each one was active"></a>
      <br><strong>Captured sessions, searchable by project</strong>
    </td>
    <td width="50%" valign="top">
      <a href="docs/user-guide/images/fleet.png"><img src="docs/user-guide/images/fleet.png" alt="A fleet graph: a writer and a reviewer session working, with the messages between them"></a>
      <br><strong>A fleet of sessions and the messages between them</strong>
    </td>
  </tr>
</table>

## Before you run it

**mike has no general login or multi-user isolation, so use it only on a computer nobody else uses.** Local access remains broadly trusted: programs on the machine can read captures, change ordinary settings and start sessions. Specific token-protected operations do not make this a multi-user security boundary. Keep it on the loopback address it starts with. Remote access is not supported. [SECURITY](docs/SECURITY.md) has the full trust boundary.

**Use your own client sign-in.** mike forwards routed requests using the client’s credentials. Capture is not a secret scrubber for request bodies or URLs; see [Privacy](docs/user-guide/privacy.md) for storage, masking and optional outbound calls.

## How it works

Clients send model traffic to mike’s local proxy on `:9988`; Codex uses its own route on the same proxy. mike forwards the traffic upstream and retains eligible captures. The browser UI on `:9990` and the `mike-mcp` companion read that history through the local inspect API on `:9989`.

The diagram shows the Claude Code route:

![A request goes through mike to Anthropic, the original and the response are stored, and the web UI and mike-mcp read them](docs/animations/mike-overview.svg)

Named for Mike, the thinkum dinkum who ran the Moon in Heinlein's *The Moon Is a Harsh Mistress*. He heard every line on Luna and forgot nothing. This one settles for the sessions you route through it.

A name clash to know about: the MkDocs tool also called `mike` may be on your `PATH`. Check with `which -a mike`.

[More animated walkthroughs](docs/animations/README.md) cover each part. [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) has the design and its reasons.

## Documentation

The [user guide](docs/user-guide/README.md) covers everything a user needs: [install](docs/user-guide/install.md), [setup](docs/user-guide/setup.md), [every page and command](docs/user-guide/pages.md), and [what to do when something looks wrong](docs/user-guide/troubleshooting.md).

Reference and contributor docs. Start with the system map: one page that lists everything mike can do, where each ability lives in the code and how to verify it.

| Doc | What it holds |
|---|---|
| [`docs/SYSTEM_MAP.md`](docs/SYSTEM_MAP.md) | Every capability, its surface, its default and its code; the index of all other docs |
| [`docs/FEATURES.md`](docs/FEATURES.md) | Every optional feature, its default and what it does to traffic |
| [`docs/CONFIGURATION.md`](docs/CONFIGURATION.md) | Boot config and every `MIKE_*` environment variable |
| [`docs/SECURITY.md`](docs/SECURITY.md) | What each bind exposes and what leaves the machine |
| [`docs/REQUEST_FLOW.md`](docs/REQUEST_FLOW.md) · [`docs/STARTUP_FLOW.md`](docs/STARTUP_FLOW.md) | How a request and a boot run |
| [`docs/SCHEMA.md`](docs/SCHEMA.md) | The capture database |
| [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) | Working from a checkout |
| [`docs/RELEASING.md`](docs/RELEASING.md) | How releases are built |

## Contributing

Issues and pull requests are welcome; start with [CONTRIBUTING](CONTRIBUTING.md). A source checkout runs the development stack with `./scripts/start-proxy.sh`, and [`docs/DEVELOPMENT.md`](docs/DEVELOPMENT.md) lists the scripts.

## Support

If mike saved you debugging time and you'd like to say thanks: [buy me a coffee](https://buymeacoffee.com/dawiddutoih).

## License

[MIT](./LICENSE) © Dawid du Toit
