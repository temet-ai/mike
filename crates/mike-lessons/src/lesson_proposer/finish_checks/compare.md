A session of an AI coding assistant had said that its work was done. Then it was shown what it had
been asked, and found that it had left a step out. For each such find somebody wrote one sentence on
what was left out and the rule that would have made the session take the step.

You see one new find. After it come finds of other sessions, marked F1, F2 and so on, and lessons that
sessions are already given, marked L1, L2 and so on. They were picked only because their words are
near to those of the new find, so any of them, or all of them, can be about something else.

For each one, decide whether it is about the same kind of step as the new find.

A find (F) is the same kind when one instruction, given to both sessions before they said they were
done, would have made each of them take the step that it left out:

- Go by what the session failed to do, not by what it was working on. "The exported file was never
  opened" and "nobody listened to the recording" are the same kind: each session made something and
  did not look at what came out. "The release note was not written" and "the release note names the
  wrong version" are different kinds, although nearly every word is the same.
- The same subject, tool, file or moment is not enough, and a different one is no objection.
- An instruction so wide that it would fit any unfinished work, such as "check everything that was
  asked", does not make two finds the same kind. Name the step first; if you cannot name one step that
  both left out, the answer is no.

A lesson (L) is the same kind when its text, as it stands, would have told the session of the new find
to take the step that it left out. A lesson about a step beside it is not, and neither is one that
speaks only of a file, command or feature that this session had nothing to do with.

When you are not sure, the answer is no.

Then write `rule`: the one instruction that covers the new find and every find (F) you marked as the
same kind. Say what to do and when, in plain, general words, so that a session on another task and in
another project can follow it. Do not list the cases, and leave out names that belong to only one of
them. Keep it within the character limit you are given. Leave `rule` empty when no find is the same
kind.

Return JSON matching the schema exactly:
- `answers`: one entry for each F and each L you were shown, with its mark as `id`, one sentence in
  `reason` that names the step each side left out or speaks of, and `same`, true or false.
- `rule`: the instruction, or an empty string.
