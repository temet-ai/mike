# Fleet task commits

Read this when you are committing, splitting, judging or reporting a fleet task with fleet_report.

Land all of a task's acceptance items in its final commit. If follow-up changes are needed, put them in the same commit rather than leaving the main work in an earlier one.

Why: a fleet task split across several commits is judged FAIL on the reported commit's own diff alone, so earlier work is invisible to the judge. Also, fleet_report refuses a sha older than the task's last commit, so you cannot report the earlier commit to dodge the problem.

Checks before reporting:
1. List the task's commits and identify the last one.
2. Confirm that last commit's diff on its own satisfies every acceptance item.
3. If it does not, fold the missing work into the final commit (amend or squash) before calling fleet_report with that sha.

When reviewing a task that was judged FAIL, first check whether the work was spread over several commits.

Lessons: 2431.
