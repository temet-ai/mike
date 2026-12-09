/**
 * LLM worker ownership lists jobs by their key (`decisions_loop`). The scheduled-jobs API names the ones that
 * run on a schedule ("Decisions loop"); the rest are named here, and a job whose component was removed
 * is left out so it does not show a stale heartbeat.
 */

/** Lease keys whose component no longer exists. */
export const REMOVED_LEASE_JOBS: ReadonlySet<string> = new Set(['compressor_loop']);

const OTHER_NAMES: Readonly<Record<string, string>> = {
	side_call_roster: 'Side call roster',
	wright_engineer: 'Wright engineer'
};

/** The name Home and the scheduled-jobs list use for a key, else a sentence-case reading of the key. */
export function leaseJobName(key: string, scheduled: ReadonlyMap<string, string>): string {
	const named = scheduled.get(key) ?? OTHER_NAMES[key];
	if (named) return named;
	const words = key.replace(/_/g, ' ').trim();
	return words.charAt(0).toUpperCase() + words.slice(1);
}
