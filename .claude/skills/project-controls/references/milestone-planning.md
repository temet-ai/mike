# Milestone planning

Read this when you are planning or reviewing milestones and issues for a new state, component or design.

Start from what the operator said they want to achieve and use their words in the milestone and issues. They rejected a plan whose parts had nothing to do with their request (their example: 'live, idle or ended', and 'each machine's build and what it can run'). If an issue does not trace to that goal, remove it.

Then map the existing code that would be affected and should use the new state, component or design: the consumers and call sites to migrate. Put that integration work in each issue, naming the code that must read from the new thing.

Why: building the thing is not enough; the aim is that it is fully integrated. An issue that only creates the component leaves old code using old paths.

Checks for each issue:
1. Does it say what outcome the operator wants?
2. Does it name the consumers or call sites that must read from the new thing?
3. Is there a concrete piece of integration, not just construction?

Lessons: 3851.
