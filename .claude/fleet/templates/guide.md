# mike's user guide: how a page is written

`docs/user-guide/` is the source of mike's guide on temet.ai/docs/mike/, beside radar's.
The site shows the guide of the latest published release: `scripts/publish-user-guide`
copies it there once a release is published, and `--ref main` publishes a correction that
cannot wait (`docs/RELEASING.md`, "The guide on temet.ai"). Nobody edits it on the site.
`scripts/publish-user-guide --status` says which guide the site holds.

Read first, in this order:

1. Two radar pages for the shape: `docs/user-guide/work.md` and `pages.md` in radar
   (<https://github.com/temet-ai/radar/tree/main/docs/user-guide>).
2. `site/COPY.md` in the temet.ai site's repository, when you have a checkout of it, for the editing standard. Read "Radar" as
   the product being described; the rules are the same.
3. Your current page in `docs/user-guide/`, if you have one, then the source named in your brief.

## The shape

- A page covers one part of mike and is named for what the reader does there. The title says
  that (`# Start and manage Claude Code sessions`), not the module's name.
- It opens with what the part is for, what it does for the reader and what it leaves alone,
  in plain words. Then how to open or reach it: the route, the command or the setting.
- Then a picture where there is a screen, then the worked example, then the rest of what the
  reader can do, each under a `##` heading that names the task.
- Steps are numbered, name the exact control or command, and end with what the reader should
  see.
- Every part says what it looks like empty, switched off or unavailable, and what to do then.
- Say what changes what is sent to Anthropic and what leaves the machine, and link
  [Privacy](privacy.md), wherever a feature does either.
- A page teaches. Long lists of tools, flags and settings go in the reference pages, and a
  part page links them.
- One name per thing, the name the interface shows. Write `mike` in lower case. No internal
  terms: no module, crate, table, worker or issue names, no "seat", "pipeline" or
  "reverse proxy" outside a page that needs the term and explains it.

## The worked example

Every page continues one fictional example, as radar's pages continue `WATCH-12`:

- The folder is `~/projects/site`, a small website. Its session is named `docs`, role `writer`,
  goal "Rewrite the install page".
- Halfway through, the reader corrects Claude: "Put Homebrew first on the install page."
- That one correction carries through the guide: it is read in the session's timeline, found
  by search, kept as a lesson, offered to a later session, and a steerer or filter rule is
  shown on the same work.

Use it where it teaches something and leave it out of pure reference pages. Say it is fictional
once on the page that first shows a capture. Never use real prompts, session ids, machine names,
addresses or anything else read from the live capture.

## What the site needs

The site's renderer breaks on anything else, and `scripts/check-user-guide` checks it:

- Exactly one `# ` title per file, then `## ` sections whose text is unique within the page.
- Links are relative `name.md` or `name.md#anchor`, only to pages in the map below. Heading ids
  are the slugified heading text.
- Images are `images/name.png`, and that folder holds PNGs only. Embed only names from your
  brief's shot list; T2 produces them.
- No frontmatter, no raw HTML and no HTML comments, no footnotes.
- A link to `github.com/temet-ai/mike/...` is fine; it resolves once the repository is public.

## Truth

- The source is the authority. `docs/*.md` outside this folder can be stale, and GETTING_STARTED,
  RECOVERY, CONFIGURATION, MCP_BRIDGE, LAUNCH_DOMAIN and FEATURES are known to contradict the
  code in places. Where a doc and the code disagree, follow the code.
- Check every command, flag, default, path, route and setting name against the source.
- Write what is true of an installed mike today. If something is broken, untested or missing,
  the page says so, and you write a `finding` note with what you saw. Never change the product
  to fit the page.

## The page map

Pages are fixed for this run: link to any of them even if it is not written yet. Each is owned by
one task. Anything that was `memory-and-steering.md` now lives on `memory.md`, `steering.md` or
`filters.md`.

| Group | Pages |
|---|---|
| Start | `README.md`, `quickstart.md`, `install.md`, `setup.md`, `pages.md` |
| Watch | `web-ui.md`, `reading-sessions.md`, `projects.md`, `flagged-responses.md`, `prompts-and-agents.md`, `terminal.md` |
| Change what is sent | `memory.md`, `steering.md`, `judge.md`, `filters.md`, `compression.md` |
| Work with sessions | `mcp.md`, `sessions.md`, `fleets.md`, `threads.md`, `mods.md` |
| Reference | `command-line.md`, `settings.md`, `privacy.md`, `backup-and-recovery.md`, `troubleshooting.md` |