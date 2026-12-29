import { ApiError } from '$lib/api';
import type { ExternalHref } from '$lib/resolveHref';

export type ScheduledJobState =
	'ok' | 'failing' | 'overdue' | 'never_run' | 'off' | 'running' | 'unavailable';

export type ScheduledJobScope = 'this_machine' | 'one_machine';

export type ScheduledJobTrigger = 'schedule' | 'manual';

export type ScheduledJobGroup = 'learning_and_memory' | 'measurement' | 'builds_and_tests';

/** How the worker that holds a leased job's role stands, across the machines. */
export type RoleStatus =
	| 'running'
	| 'quiet_on_schedule'
	| 'off'
	| 'stopped'
	| 'holder_down'
	| 'build_predates_state'
	| 'retired'
	| 'held_by_nobody'
	| 'lease_expired'
	| 'quota_wait'
	| 'not_admitted';

/** How an unleased job's worker stands on this machine, from its own record. */
export type WorkerStatus = 'running' | 'idle' | 'declined' | 'off' | 'not_started';

export interface ScheduledJobWindow {
	period: 'hour' | 'day' | 'week';
	/** "Mon".."Sun" for a weekly job, else null. */
	weekday: string | null;
	/** Hours in window order (may wrap midnight, e.g. [20,21,22,23,0,1,2,3]). */
	hours_utc: number[];
	minute: number;
}

/** How often in a row the job has failed the same way. */
export interface RepeatedRuns {
	times: number;
	since: string;
}

export interface ScheduledJob {
	id: string;
	label: string;
	description: string;
	schedule: string;
	scope: ScheduledJobScope;
	owner_machine_uuid: string | null;
	/** The owner machine's name; null when it has none, then show the short uuid. */
	owner_machine_name: string | null;
	enabled: boolean;
	state: ScheduledJobState;
	last_started_at: string | null;
	last_finished_at: string | null;
	last_exit_code: number | null;
	last_output_tail: string | null;
	next_run_at: string | null;
	/** Set while a run is in progress. */
	running_since: string | null;
	/** Set from a "Run now" press until the worker picks the request up. */
	run_requested_at: string | null;
	/** What started the last run; null when there is no recorded run. */
	last_trigger: ScheduledJobTrigger | null;
	consecutive_failures: number;
	/** Null when the job does not keep failing the same way, or from a proxy that does not say. */
	repeated: RepeatedRuns | null;
	detail: string;
	fix: string;
	/** Which block of the panel the job sits in; null from a proxy that does not say. */
	group: ScheduledJobGroup | null;
	/** When the job may start, in UTC; null from a proxy that does not say. */
	window: ScheduledJobWindow | null;
	/** The setting the on/off switch writes; null from a proxy that does not say. */
	enabled_key: string | null;
	/** A leased job's role status; null for an unleased job or from a proxy that does not say. */
	role_status: RoleStatus | null;
	/** An unleased job's worker status on this machine; null for a leased job. */
	worker_status: WorkerStatus | null;
	/** Why the worker declined or is off, e.g. no_checkout or disabled_setting. */
	worker_status_reason: string | null;
}

export interface ScheduledJobsResponse {
	machine_uuid: string | null;
	machine_name: string | null;
	jobs: ScheduledJob[];
}

export async function getScheduledJobs(): Promise<ScheduledJobsResponse> {
	const path = '/api/scheduled-jobs';
	const res = await fetch(path, { headers: { accept: 'application/json' } });
	if (!res.ok) {
		throw new ApiError(`GET ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
	}
	const data = (await res.json()) as Partial<ScheduledJobsResponse>;
	return {
		machine_uuid: data.machine_uuid ?? null,
		machine_name: data.machine_name ?? null,
		jobs: (data.jobs ?? []).map((job) => ({
			...job,
			running_since: job.running_since ?? null,
			run_requested_at: job.run_requested_at ?? null,
			last_trigger: job.last_trigger ?? null,
			repeated: job.repeated ?? null,
			group: job.group ?? null,
			window: job.window ?? null,
			enabled_key: job.enabled_key ?? null,
			role_status: job.role_status ?? null,
			worker_status: job.worker_status ?? null,
			worker_status_reason: job.worker_status_reason ?? null
		}))
	};
}

export interface RunJobAccepted {
	job: string;
	run_requested_at: string;
	already_requested: boolean;
}

/** Where the report a run kept opens, as plain text. */
export function runReportHref(runId: number): ExternalHref {
	return `/api/scheduled-jobs/runs/${runId}/report`;
}

/**
 * Asks the proxy to run one job now. The browser adds the Origin header the route checks.
 * A refusal (409) throws an ApiError whose message is the proxy's own `error` text.
 */
export async function runScheduledJob(id: string): Promise<void> {
	const path = `/api/scheduled-jobs/${encodeURIComponent(id)}/run`;
	const res = await fetch(path, { method: 'POST', headers: { accept: 'application/json' } });
	if (res.ok) return;
	let message = `POST ${path} failed: ${res.status} ${res.statusText}`;
	try {
		const body = (await res.json()) as { error?: string };
		if (body.error) message = body.error;
	} catch {
		// The body was not JSON; the status line above stands.
	}
	throw new ApiError(message, res.status, path);
}
