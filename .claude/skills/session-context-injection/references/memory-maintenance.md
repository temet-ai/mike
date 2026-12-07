# Memory maintenance

Read this when an automated pass or session is correcting, deleting or adding Claude Code memory files or MEMORY.md pointers, or you are auditing such edits.

Edit memory files directly. When a memory/ file is wrong, stale or duplicated, correct it in place or delete it, and remove or fix its pointer line in MEMORY.md in the same change. Don't leave the fix as a proposal for someone to apply. The user prefers that the pass does the work, and a file left uncorrected keeps misleading every new session.

Keep the file and its index consistent. A pointer to a deleted file, or a file with no pointer, is a defect. After the edit, check that every MEMORY.md line points to a file that exists and that every file is listed.

Record every edit with evidence so it can be restored. For each file touched, write down these things:
- the path
- what was done (corrected, deleted or added)
- the old content or the old pointer line, or enough of it to restore
- the evidence that justified the change, such as the contradicting code, a commit or the user's statement

The record matters because direct edits have no review step. Without the old content and the reason, a wrong edit can't be found or undone.

When reviewing a maintenance pass, check each edit against this list. Flag any edit with no recorded evidence, any index mismatch, and any change that was only suggested.

Lessons: 3046.
