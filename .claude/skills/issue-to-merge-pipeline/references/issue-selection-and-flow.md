# Issue selection and flow

Read this when you are deciding which issue the factory works next, auditing the queue or why issues were skipped overnight, or checking whether the pipeline is waiting on the operator.

The factory must keep running without the operator as a bottleneck, so selection is a fixed ordering, not a question to the operator.

Priority order (highest first):
1. Operator pins.
2. The operator's focus milestones, in the order given.
3. The Roadmap Priority field.
4. Mike signals: repeats, recurring Wright causes, issues that block others.
5. Age (oldest first).

Skip, and do not stall on:
- blocked issues;
- issues with no end state (nothing to verify done against);
- oversized issues: split them into sub-issues and queue those;
- sensitive issues: the PR waits for the operator, but work proceeds up to that point.

Operator touchpoints happen only through one morning-report list. Put pins needed, sensitive PRs waiting and no-end-state issues there instead of pausing the pipeline. So to answer "is the pipeline waiting on me?", read that list; anything else waiting is a bug. Tag work with the thread software-factory.

When auditing a queue or overnight skips, check each skipped issue against the skip reasons above and name the one that applied. An issue skipped for none of them is a selection bug. Also check the order picked matches the priority list: why matters because a wrongly ordered queue silently starves pinned or milestone work.

Lessons: 3375.
