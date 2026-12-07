---
name: mod-testing
description: Test a Claude Code mod in mods/ - write claude plugin test suites that stub Claude Code's answers, mount a pane and press its buttons, and look at a pane drawn in a real terminal session through tmux, colours included. Use when writing a mod test, when a mod test fails with HooksError, or when a pane needs checking by eye.
argument-hint: <mod name>
---

# Testing a mod

Read first: <https://code.claude.com/docs/en/plugins/mods/test>, and
<https://code.claude.com/docs/en/plugins/mods/troubleshoot> when a mod does nothing
(a local copy, when the `claude-code-docs` skill is installed, is under `~/.claude/skills/claude-code-docs/docs/plugins/`). The kit's
types are in `mods/<name>/.claude-plugin/types/claude-code/index.d.ts` (`Mounted`, `MountedMembers`,
`MountPressTarget`, `MountInputTarget`).

## Writing a test

```ts
import { expect, test } from 'claude-code/testing'

test('what it does', async ($, on) => {
  on('env.get', async (_$, e) => (e.name === 'CLAUDE_CODE_PLUGIN_DIRS' ? { value: '/m/a' } : { value: undefined }))
  on('fs.read', async (_$, e, next) => (e.path === '/m/a/.claude-plugin/plugin.json' ? { value: '{"name":"a"}' } : next(e)))
  on('ui.open', async () => ({ value: { isPlaced: true } }))
  await $.command.run({ command: 'mine', args: '' })
  const pane = await $.ui.mount({
    plugin: 'mine', surface: 'terminal', component: 'Pane', requestId: 'mine',
    props: { title: 'Mine', isFocused: true, bodyColumns: 100, placement: 'dock', scroll: { offset: 0, bodyRows: 40 }, view: {} },
  })
  expect(await pane.find({ text: /^name$/ })).toBeDefined()
  await pane.press({ key: 'run-/x' })
  await pane.input({ key: 'filter', text: 'abc', kind: 'change' })
})
```

The rules that cost time here:

- The test's `on(...)` hooks sit **beneath** the plugin and stand for Claude Code. Answer every `$`
  call the code path makes (`env.get` for each variable, `fs.read`, `fs.list`, `fs.exists`,
  `session.root`, `ui.open`, `ui.close`, `http.fetch`), as `{ value }`. An unanswered call fails the
  hook with "no implementation for <event>", and the outer call reports
  "no implementation for command.run".
- `$.ui.mount` needs `plugin`, `surface` and `props`; `press` and `input` take objects
  (`{ key }`, `{ key, text, kind }`), not strings.
- A plugin answers its own command, so a test hook never sees a re-run of it. To check that a
  button runs a command, give the fixture another mod with a different command and count that one.
- Mount `surface: 'terminal'`; loop over `['terminal', 'desktop'] as const` when the mod should not
  depend on one surface.
