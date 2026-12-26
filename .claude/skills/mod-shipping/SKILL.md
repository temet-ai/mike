---
name: mod-shipping
description: Install, deploy, scope and share Claude Code mods from this repository - scripts/install-mods, CLAUDE_CODE_PLUGIN_DIRS, global versus project mods (.claude/skills/<name>/), families, when a reload happens, and how to give a mod to someone else. Use when a new mod has to load in sessions, when a mod should load in one project only, when /mods or /plugin does not list a mod, or when asked to deploy or share mods.
argument-hint: <mod name, or "all">
---

# Shipping a mod

Read first: <https://code.claude.com/docs/en/plugins/loading> for plugin ids and scopes,
<https://code.claude.com/docs/en/plugins/mods/overview> for where mods run, and "Developing one" and
"Sharing a mod" in <https://code.claude.com/docs/en/plugins/mods/reference>
(a local copy, when the `claude-code-docs` skill is installed, is under `~/.claude/skills/claude-code-docs/docs/plugins/`).

## Global: every project (the default here)

`scripts/install-mods` links `~/.claude/mods/<name>` to `mods/<name>` for every folder in `mods/`
(where tether is installed, not `mike`, `mike-mail` and `thread`, whose work it does; `--backup` moves a real directory aside first; `--dry-run`
shows the plan). It prints the `CLAUDE_CODE_PLUGIN_DIRS` value; put that in the `env` block of
`~/.claude/settings.json`, changing only that key. Claude Code reads the variable from the process
environment or that file only, never a project's settings. Each such mod loads as `<name>@inline`.

A new session loads the new code; an open session reloads a watched folder when it changes, or
on `/reload-plugins`.

## One project only

Claude Code loads a plugin folder found at the project's `.claude/skills/<name>/` (one with
`.claude-plugin/plugin.json`) as `<name>@skills-dir`, only in that project:

- only from the `.claude/skills/` of the folder the session started in (or moved to with `/cd`),
  not from a parent: launch from the repository root;
- only after the person accepts that folder's workspace trust prompt (`-p` is not enough);
- on by default (`defaultEnabled` in `plugin.json` defaults to `true`; a settings file can set
  `"<name>@skills-dir": false`);
- its MCP servers need approval and its background monitors do not load; its hooks module runs.

So a project mod is committed with that project, under its `.claude/skills/`. `/mods` lists it
first, under "This project". `scripts/install-mods` only installs globally.

A copy under `~/.claude/skills/<name>/` also loads, in every project, and shadows a project copy of
the same name.

## Families

A family is ours, not Claude Code's: mods that name the same `"family"` in `.claude-plugin/mod.json`
are listed together by `/mods`. It changes nothing about loading.

## Giving a mod to someone else

One file makes a repository a marketplace (`.claude-plugin/marketplace.json`), and the person types
`/plugin install <mod> --marketplace <owner>/<repo>`. See "Sharing a mod" in `reference.md`. None
of our mods is published this way yet.
