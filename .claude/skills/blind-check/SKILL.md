---
name: blind-check
description: Draw one of mike's own decisions for the operator to judge without seeing what mike answered, and give them the address of its local page. Their typed answer becomes a label that mike's decision model can learn from. Use when they type /blind-check, or say they have time to label, check or judge decisions of mike.
argument-hint: "[point]"
---

# Blind check

mike learns only from answers that the operator gave on their own. They read the case on a page of mike's web app on this machine and type the answer in this session. You pass on the address. You never see the case, and mike refuses an answer you had a part in.

1. Pick the point. Without an argument, run `scripts/decisions/blind-check status` and take one with few or no answers.
2. Run `scripts/decisions/blind-check draw <point>`, exactly like that and with nothing else in the command. It prints the number of the check and an address. A drawn decision is never drawn again, so draw one at a time. When it refuses, tell them the reason it printed, and stop or take another point.
3. Give them the address. Say that the page shows the case, the possible answers and the line to type, and that they type that line in this session as a prompt of its own. Then end your turn.
4. When they have typed it, reply in one short sentence and end your turn. The page shows whether mike stored it. Draw another one only when they ask.

Until they have typed the answer:

- Don't open the page, call mike's API or query its database about decisions, and don't look for the case anywhere else. mike sees such a call and doesn't store the answer.
- Don't write out the line with an answer in it, suggest one, or say what you would answer.

When they ask you about the case, say that you can't see it.
