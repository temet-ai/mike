---
name: mod-authoring
description: Write or change a Claude Code mod (a plugin of function hooks) that lives in this repository's mods/ folder - mike, fleet-comms, mike-mail, thread, wiretap, mods, or a new one. Covers the folder layout, the mod.json self-description and family, where the API types are, the reload loop, and which Claude Code mod documentation page answers which question. Use before creating a mod, adding a command, pane, band, status line item or hook to one, or when a mod does nothing and you need to know why. For drawing see mod-interface, for tests mod-testing, for installing mod-shipping.
argument-hint: <mod name, e.g. mods or fleet-comms>
---

# Writing a mod in this repository

A mod is a Claude Code plugin whose hooks are TypeScript functions. Ours live in `mods/<name>/`,
are linked into `~/.claude/mods/<name>` by `scripts/install-mods`, and load in every session
through `CLAUDE_CODE_PLUGIN_DIRS`. **Saving a file under `mods/` is a deploy**: the installed
link points at the checkout, and an interactive session reloads a mod when its folder changes.

## Read the documentation first, not memory

Read the official page that answers the question, on the web at the URL shown. When the
`claude-code-docs` skill is installed, it keeps a local copy of each page.

| Question | Web | Local copy, when installed (`~/.claude/skills/claude-code-docs/docs/plugins/mods/`) |
|---|---|---|
| What a mod can do, where mods run | <https://code.claude.com/docs/en/plugins/mods/overview> | `overview.md` |
| The write, reload, validate loop | <https://code.claude.com/docs/en/plugins/mods/create> | `create.md` |
| Every event, method, render site, element and limit | <https://code.claude.com/docs/en/plugins/mods/reference> | `reference.md` |
| Hooks on tool calls, prompts, turns; matchers; other mods | <https://code.claude.com/docs/en/plugins/mods/events> | `events.md` |
| Commands, tools, model calls, timers, files, network, messaging | <https://code.claude.com/docs/en/plugins/mods/api> | `api.md` |
| Panes, bands, buttons, fields, state | <https://code.claude.com/docs/en/plugins/mods/interface> | `interface.md`, `gallery.md` |
| Tests | <https://code.claude.com/docs/en/plugins/mods/test> | `test.md` |
| "My mod does nothing" | <https://code.claude.com/docs/en/plugins/mods/troubleshoot> | `troubleshoot.md` |
| Managed settings and policy | <https://code.claude.com/docs/en/plugins/mods/admin> | `admin.md` |
| How plugins load, ids, `@inline` / `@skills-dir` | <https://code.claude.com/docs/en/plugins/loading> | `../loading.md` |
| `plugin.json` fields | <https://code.claude.com/docs/en/plugins/manifest-reference> | `../manifest-reference.md` |

**The types are the final word.** Every loaded mod has this build's API declarations beside it:
`mods/<name>/.claude-plugin/types/claude-code/index.d.ts` (very large, git-ignored,
rewritten at each load). Grep it for the name at hand (`'tool.call'`, `ButtonProps`,
`          open: (`) and read the declaration and its doc comment. The built-in
`plugin-authoring` skill writes the same file for a mod that has not loaded yet.

## The folder

```
mods/<name>/
  .claude-plugin/plugin.json    name, version, description, "types" when it keeps $.state
  .claude-plugin/mod.json       what /mods shows: tagline, family, offers (ours, not Claude Code's)
  hooks/hooks.json              { "modules": ["./register.tsx"] }
  hooks/register.tsx            export const register: Register = (on, options) => { ... }
  hooks/<region>.tsx            a surface module, when a Client element draws a region (see mod-interface)
  types/index.d.ts              the $.state contract, when the mod keeps state
  tests/<name>.test.ts          run by `claude plugin test mods/<name>`
  tsconfig.json                 { "extends": "./.claude-plugin/types/tsconfig.json" }
```

Never put the self-description in `plugin.json`: `claude plugin validate` warns about unknown
keys there and reads a key named `hooks` as a hooks declaration, failing the mod.

## mod.json: how a mod describes itself

```json
{
  "tagline": "One line, in everyday words, about what the mod does for you",
  "family": "mike",
  "offers": {
    "commands": ["/name"],
    "panes": ["Pane title"],
    "bands": ["what shows above the prompt"],
    "status": ["what shows on the status line"],
    "buttons": [{ "label": "Name", "command": "/name" }],
    "acts": ["what it does to the session on its own"]
  }
}
```

Every key is optional. Keep each phrase to a few words: `/mods` lays them out in columns. Mods that
name the same `family` are listed together; every mod here except `mods` is in `mike`.
`buttons` puts a chip on the row the `mods` mod draws on the hint line under the prompt; its
`label` says what opens, in one everyday word, and pressing it runs the `command` with no
arguments, so a command that needs an argument gets no button.

A mod that draws in the band above the prompt keeps what the mods after it draw there: it puts
`await next(e)` among the children of its tree instead of returning its own tree alone (see
`over` in `fleet-comms/hooks/register.tsx`). A tree returned on its own replaces the row of
buttons and every later mod's band.

Every save under `mods/` reloads the mod in every open session. A `$.state` key missing from
`types/index.d.ts` fails `claude plugin validate`.

## Things that bite

- A hook that throws is skipped and the chain goes on without it. A guard writes `.catch(...)` (see
  `reference.md`, "Developing one").
- `$.env.get` and `$.env.set` take string literals only; validate lists the names.
- A mod's own module variables reset at every reload; `$.state` and `$.store` survive.
- `CLAUDE_CODE_PLUGIN_DIRS` is read from the environment or `~/.claude/settings.json` only, never a
  project's settings.
- `$.command.run` is refused inside a `command.run` hook: "it would wait on the turn this hook is
  holding; answer { text } instead, or run it from a later event (turn.complete)". Run a command
  from `turn.complete` or a timer, as fleet-comms arms the built-in `/goal` (`armGoal` in its
  `register.tsx`).
