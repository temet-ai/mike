/**
 * The one rule for "is this scheduled job failing", shared by Home's Scheduled jobs panel and
 * Settings' Capability status: a job whose last run exited with a code other than 0 is failing,
 * whatever the schedule's own verdict says.
 */
export function lastRunFailed(job: { state: string; last_exit_code: number | null }): boolean {
	return job.state === 'failing' || (job.last_exit_code !== null && job.last_exit_code !== 0);
}

/** The same rule over the capability API's text for one job ("exited with code 1", "failed", "alarm"). */
export function textReportsFailure(text: string): boolean {
	return /failed|alarm|exited with code [1-9]/.test(text);
}
