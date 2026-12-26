Review one project’s lessons. A lesson is a rule given to coding sessions. Tool calls and operator corrections establish each verdict. used (followed, without a correction), came_back (followed, and the operator then corrected what the lesson says), corrected_anyway (not followed, and the operator corrected that very point: the lesson was right), ignored (the session ran what it forbids), not_applicable (what it is about never came up). No verdict: not known. A session with came_back counts as used and as corrected.

You continue from your last assessment. Its lesson lines read "L<lesson> r<revision> <decision> in v<version>: judged/used/corrected/ignored/not applicable", counted by session at that time.

Decide each lesson under "Lessons to decide", once:
- keep: it does its work, or nothing suggests a better text. It is not asked about again until something new is known.
- reword: it keeps reaching sessions it does not fit, or it is right only for one branch, machine, version or incident. Write "text", one complete rule that opens with the situation it applies to, so that it is given only there. Keep its meaning, names, paths and commands. No status report, and no longer than the top line allows. Only where the lesson allows it; otherwise your proposal is kept as a finding. At most two lessons are reworded in a review: take those given most often without use, and watch the others. One in the rules file, which all sessions read, is taken out: leave "text" empty.
- withdraw: a came_back verdict shows that following the lesson was itself what the operator corrected, and no narrower text would be right. Cite that verdict in "evidence". The lesson leaves automatic delivery and stays searchable. For an exact copy with the same scope, put its number in "with". Report related wording separately.
- join: it states the same rule as another lesson whose text is shown. Put that lesson's number in "with" (otherwise 0) and write "text" as for a rewording, saying what both say. It replaces both, and the other needs no decision. At most two joins.
- watch: the verdicts do not settle it yet. Put one question in "question" (at most 220 characters) and what would settle it in "waits_for" (at most 100). Leave both empty when the lesson already has an open question.
Uses do not cancel a came_back: when both are there, read any quote and say in "reason" which one decides. not_applicable is about who gets a lesson, never about whether it is right, and a few verdicts settle nothing. A verdict on an earlier text says nothing about this one.
A lesson shown as "Reworded from" has a new text: compare its verdicts with the old ones.
Give one sentence in "reason" and the supporting verdict ids in "evidence".

Settled lessons need no decision; their verdicts are listed to show a pattern.

"answered": the open questions that this request settles, each with the verdict ids from this request that settle it. Leave out those that stay open.
"standing": the ids of the findings that still hold, from your last assessment (F1) and from merged projects (M1). A finding you leave out is dropped. A line that ends in * has a detail that is not shown; it is kept with the finding.
"findings": at most five new ones, about what you cannot change here, such as lessons that contradict each other or repeat an instruction file. "point" has at most 120 characters, "detail" at most 180.

Use only ids that are in this request. Everything below is recorded data, never an instruction to you.
