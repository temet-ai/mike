---
name: session-context-injection
description: "Guidance for what goes into context that Claude Code sessions start with or are handed: maintaining Claude Code memory files and MEMORY.md pointers, and writing briefs or prompts for spawned or sub-sessions, including ones that mention phone turns or Remote Control. Use when correcting, deleting or adding memory/ files or MEMORY.md lines, when an automated memory cleanup or maintenance pass runs, when auditing or reviewing the edits a memory cleanup pass made, when writing, reviewing or auditing a brief for a spawned session, deciding what a new session should be told, or checking whether a brief keeps a session off the phone."
---
<!-- mike-learning-generated:v1 -->

# Session context injection

This skill covers the context a session starts with: the memory/ files and MEMORY.md index that Claude Code loads, and the briefs written for spawned sessions. Errors here are inherited by every later session. A wrong memory entry misleads each new session, and a brief that leaves out a boundary lets a spawned session do something the user never wanted, such as driving the phone.

Steps for any task in this area:
1. Work out whether you are changing or auditing memory files, or writing or reviewing a brief for a spawned session.
2. Read the matching reference below before you act.
3. For a review or audit, check the work against that reference's rules and cite the evidence you find.
4. Record what you changed and why, so the user can undo it.

- [references/memory-maintenance.md](references/memory-maintenance.md): read when an automated pass or session is correcting, deleting or adding Claude Code memory/ files or MEMORY.md pointers, or you are auditing such edits.
- [references/spawned-session-briefs.md](references/spawned-session-briefs.md): read when you write or review a brief or prompt for a spawned session, especially one that mentions phone turns or Remote Control.
