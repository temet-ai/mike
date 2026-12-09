---
name: mod-interface
description: Design and draw a Claude Code mod's interface - a pane, a band above the prompt, a status line entry, buttons, a filter field - so it reads at a glance and works with the mouse as well as the keyboard. Holds what the terminal really draws and the design rules the operator set for /mods. Use when a mod's pane looks like a wall of text, when clicking does nothing, when a highlight or colour does not show, or before drawing any new mod UI.
argument-hint: <mod name and what to draw>
---

# Drawing a mod's interface

Read first: <https://code.claude.com/docs/en/plugins/mods/interface> and
<https://code.claude.com/docs/en/plugins/mods/gallery> for every element with screenshots
(a local copy, when the `claude-code-docs` skill is installed, is under `~/.claude/skills/claude-code-docs/docs/plugins/`), then the
element's props in `mods/<name>/.claude-plugin/types/claude-code/index.d.ts` (`BoxProps`,
`TextProps`, `ButtonProps`, `InputProps`, `SelectProps`, `LinkProps`). The pane in
`mods/mods/hooks/register.tsx` is a worked example of everything below.

## What the operator asked for

- **No wall of text.** Lay information out in columns a person can scan, not paragraphs.
- **No symbols that need a legend.** `⌘ ▤ ▔ ▁ ↯` with counts under them was rejected as unclear.
  Head columns with plain words (`name | /command | produces | auto`) and put the real values in them.
- **No summary counts for their own sake.** "4 commands you can type" tiles were rejected.
- **Everything the eye needs, without clicking.** Show each item's description in its row; do not
  hide the overview behind selecting a row.
- **Mouse and keyboard both.** Anything that looks pressable is a `Button`.
- **Action buttons are bracketed.** Asked whether fleet-comms' buttons should read `[ Hide details ]`
  or `s: Hide details`, he chose "[Hide details]". Give an action Button `variant="secondary"` (one
  `"primary"` for the main action, e.g. a confirming "Yes, stop") and keep its `hotkey`. An item
  inside a table that is itself the thing (a `/command` to run, a task id to open) stays `plain`
  with an underline hover, so the table still reads as a table.
- **Hover and visible structure.** Rows have visible borders, and the one under the pointer lights up.
- **Group related things** under a heading (this project, a family, global).
- **An alarm carries its resolution.** On fleet-comms' NO SEAT IS OPEN he said: "if that is
  supposed to be a call to action..there needs to be a call to action resolution". An alarm in a
  pane, band, status line or toast says why it holds and is drawn with the Button that resolves it
  (Stop fleet, with a confirming second press) and a Dismiss keyed on its content, so it goes quiet
  until it changes. Without those it is a note, not an alarm.

## What the terminal actually does

Verified by drawing in a real session (tmux `capture-pane -e`), not only by reading:

| Want | Works | Does not work |
|---|---|---|
| Click something | `Button` (`plain` draws no brackets; `hotkey` draws `1: label`), or a `Client` region whose module takes the pointer itself | A `Box` or `Text` in a hooks module has no press handler |
| Something clickable under the prompt | A tree returned at the `PromptHint` site (the hint line: Claude Code keeps its mode pill, your tree replaces the hint text, so draw `e.props.hint` yourself to keep it) or at `SessionMode` (the mode labels at the footer's right edge, cramped). Buttons and `Client` regions take clicks at both; `mods/mods` draws its chip row at `PromptHint` | The `⚠ mod:` status lines (`$.ui.status`) are one string each and take no tree |
| Another mod's status line, folded into your row | Hook `ui.status`: `next.origin.plugin` names the mod that called `$.ui.status`, `e.text` is its line. Keep the text in `$.state` (a module variable does not redraw) and pass `next({ ...e, text: undefined })` so Claude Code clears that mod's own `⚠` line; pass `next(e)` to leave it. `mods/mods` does this | Swallowing the call without `next`: a line pinned before your mod loaded would stay on screen for good |
| Fit a footer row to the width | Cut the strings yourself from `e.viewport.columns`, which at `PromptHint` is the transcript column's width (55% of the terminal while a pane is docked), minus about 30 for the mode pill | `width` on the Box or `wrap="truncate-end"` on the Text: the engine's footer row shrinks your box and squeezes a `Client` region's chips instead of trimming the text |
| A button styled your own way (a filled chip, a hover colour, a pressed look, an alert colour) | A `Client` element: a second file of the mod draws the region with `Box`/`Text` and gets `enter`/`move`/`down`/`up`/`leave` pointer events, local state and a frame clock; it `post`s a press and the hooks run the command on `ui.message`. Worked example: `mods/mods/hooks/row.tsx` with its `ui.render`, `ui.message` and `ui.fault` hooks in `register.tsx` | Styling a `Button`: it draws `[ label ]` bold, in accent for `variant="primary"`, grey for `dimColor`, and nothing else; a background fill behind it stops at its cells |
| A clickable row of columns | A `Button` per cell that acts (a name, a `/command`) | A `Button` around `Box` children: its label is one string |
| Highlight a row | A bordered `Box` (`borderStyle="round"`), `borderColor` for the chosen row | `backgroundColor` on a `Box`: it paints only cells holding text and wiped child `Text` backgrounds |
| Hover | `hover={{ borderColor }}` on a **keyed** `Box` that already has a border; `hover={{ underline: true }}` on a `Button` | Hover cannot add a border, and is refused outside a keyed `Box` unless it names a `scope` |
| Coloured chips | `Text` with `backgroundColor` and `color`; it fills only as wide as the text | Colouring a `Button` label: `ButtonProps` has no colour |
| Size to the pane | `e.props.bodyColumns` (the pane's width) | `e.viewport.columns` (the terminal's width): cards overflowed the pane and were clipped |
| A colour that follows the theme | Theme keys: `text`, `inactive`, `subtle`, `suggestion`, `success`, `warning`, `error`, `claude` | Fixed hex values look wrong on a light theme; a near-background grey (`#262624`) reads as no border |

Border styles the terminal draws: `single`, `double`, `round`, `bold`, `singleDouble`,
`doubleSingle`, `classic`, `arrow`, `dashed`, `quote`. Anything else draws no border.

What a `Client` module costs: it gets no `$`, so everything it needs
comes in as `props` and everything it decides goes out as a `post`; the keyboard reaches it only
after a click has focused it, so a row of chips has no Tab path where a row of Buttons had one;
a `setState` on three renders in a row with nothing between unmounts it; and tmux passes no
pointer events through, so look at hover in a real terminal, not in a tmux capture. Handle
`ui.fault` and draw a plain fallback, so a module that fails to load leaves the mod usable.
Claude Code is React on every surface: the terminal draws the tree with Ink, the Desktop app as
a flex div and styled spans, so the same module is styled on both.

## Pane basics

- Open from a command with `$.ui.open({ id, title, focus: true, closeOnEscape: true })`; a pane the
  person asked for is placed at any width, one opened unasked only from 144 columns.
- Draw it in `on('ui.render', { component: 'Pane', requestId: id }, ...)`; get elements from
  `$.ui.resolve(e)`.
- Keep what the person changes (a filter, a choice) in `$.state` through `atom` / `read` / `update`,
  declared in `types/index.d.ts` and named by `"types"` in `plugin.json`; a write redraws.
- A Button that runs another mod's command: close the pane (`$.ui.close({ id })`), then
  `$.command.run({ command, args: '' })`, then `$.ui.toast` any text it returns.
- `Input` with `onInput` filters as the person types; `value` holds what is drawn.
- Keep one footer line saying what to click or press, in words.

## Look at it once

When you think it is done, draw it once in a real terminal and read the text and colour codes
(mod-testing, "See it drawn"). A test that finds an element does not show that it is visible, aligned or highlighted.
