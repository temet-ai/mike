import type { Component } from 'svelte';
import {
	AlarmClock,
	Ban,
	CircleCheck,
	CircleDashed,
	CircleOff,
	CircleX,
	Hourglass,
	Loader,
	Monitor,
	TriangleAlert
} from '@lucide/svelte';
import type { ScheduledJob, ScheduledJobGroup } from '$lib/api/scheduledJobs';
import type { StatusMarkTone } from '$lib/components/ui/status-mark';
import { machineLabel } from '$lib/format';
import { alarmLines, lastRunFailed, raisedAlarm, type AlarmLine } from '$lib/scheduledJobStatus';
import { formatRelative, parseIso } from '$lib/time';
import { isHealthy, roleMark, workerMark, type WorkerMark } from '$lib/workerStatus';
import { localClock, windowStart, zoneName, zonedParts } from './jobClock';

export type JobStatus =
	| 'unavailable'
	| 'elsewhere'
	| 'running'
	| 'queued'
	| 'off'
	| 'failing'
	| 'overdue'
	| 'alarm'
	| 'never_run'
	| 'ok';

interface StatusLook {
	icon: Component;
	word: string;
	tone: StatusMarkTone;
	spin?: boolean;
}

export const STATUS_LOOK: Record<JobStatus, StatusLook> = {
	unavailable: { icon: Ban, word: 'no scripts', tone: 'quiet' },
	elsewhere: { icon: Monitor, word: 'elsewhere', tone: 'quiet' },
	running: { icon: Loader, word: 'running', tone: 'info', spin: true },
	queued: { icon: Hourglass, word: 'queued', tone: 'strong' },
	off: { icon: CircleOff, word: 'off', tone: 'quiet' },
	failing: { icon: CircleX, word: 'failing', tone: 'danger' },
	overdue: { icon: AlarmClock, word: 'late', tone: 'warning' },
	alarm: { icon: TriangleAlert, word: 'raised an alarm', tone: 'warning' },
	never_run: { icon: CircleDashed, word: 'never ran', tone: 'warning' },
	ok: { icon: CircleCheck, word: 'ran well', tone: 'success' }
};

/** The rows that ask for a look. */
export const ATTENTION: readonly JobStatus[] = ['failing', 'overdue', 'alarm', 'never_run'];

export type LaneTone = 'neutral' | 'live' | 'danger' | 'warning' | 'hollow';

export interface RowView {
	status: JobStatus;
	icon: Component;
	word: string;
	tone: StatusMarkTone;
	spin: boolean;
	statusTip: string;
	attention: boolean;
	lastRan: string;
	/** How often in a row it has failed the same way; takes the place of lastRan. Null when it has not. */
	streak: string | null;
	next: string;
	runDisabled: boolean;
	runTip: string;
	runVariant: 'default' | 'outline';
	laneTone: LaneTone;
	/**
	 * How the job's worker stands when that needs a look: its role's status, or this machine's record for
	 * an unleased job. Null when the worker is healthy (its words join statusTip instead) or unknown.
	 */
	worker: WorkerMark | null;
	/** The alarms the last run raised, in the job's own words. */
	alarms: AlarmLine[];
}

export interface RowContext {
	queued: boolean;
	machineUuid: string | null;
	now: number;
	timeZone: string;
}

/** True for a one-machine job whose owner is a machine other than this one. */
export function runsOnAnotherMachine(job: ScheduledJob, machineUuid: string | null): boolean {
	return (
		job.scope === 'one_machine' &&
		job.owner_machine_uuid !== null &&
		machineUuid !== null &&
		job.owner_machine_uuid !== machineUuid
	);
}

function compactSpan(ms: number): string {
	const sec = Math.floor(ms / 1_000);
	if (sec < 60) return `${sec}s`;
	const min = Math.floor(sec / 60);
	if (min < 60) return `${min}m`;
	const hr = Math.floor(min / 60);
	if (hr < 24) return `${hr}h`;
	return `${Math.floor(hr / 24)}d`;
}

/** "5m ago" for a past time, "in 5m" for a future one, an em dash for no time. */
export function relativeTime(iso: string | null, now: number): string {
	const parsed = parseIso(iso);
	if (!parsed) return '—';
	const diff = parsed.getTime() - now;
	if (diff > 999) return `in ${compactSpan(diff)}`;
	return formatRelative(iso, now);
}

/** A run is in progress, or has been asked for and not yet picked up. */
export function isBusy(job: ScheduledJob, queuedHere: boolean): boolean {
	return (
		queuedHere ||
		job.state === 'running' ||
		job.running_since !== null ||
		job.run_requested_at !== null
	);
}

/** True while the job runs, as opposed to waiting to start. */
export function isRunning(job: ScheduledJob): boolean {
	return job.state === 'running' || job.running_since !== null;
}

/** A run that started at or after the missed due time answers an "overdue" verdict. */
function ranSinceDue(job: ScheduledJob): boolean {
	const started = parseIso(job.last_started_at);
	const due = parseIso(job.next_run_at);
	return started !== null && due !== null && started.getTime() >= due.getTime();
}

/** The one status a row shows; first match wins. */
export function jobStatus(
	job: ScheduledJob,
	ctx: Pick<RowContext, 'queued' | 'machineUuid'>
): JobStatus {
	if (job.state === 'unavailable') return 'unavailable';
	if (runsOnAnotherMachine(job, ctx.machineUuid)) return 'elsewhere';
	if (isRunning(job)) return 'running';
	if (ctx.queued || job.run_requested_at !== null) return 'queued';
	if (!job.enabled || job.state === 'off') return 'off';
	if (lastRunFailed(job)) return 'failing';
	if (job.state === 'overdue' && !ranSinceDue(job)) return 'overdue';
	if (job.state === 'never_run') return 'never_run';
	return raisedAlarm(job) ? 'alarm' : 'ok';
}

function lastRanLine(job: ScheduledJob, status: JobStatus, now: number): string {
	const running = status === 'running';
	const startedIso = running ? (job.running_since ?? job.last_started_at) : job.last_started_at;
	if (!parseIso(startedIso)) {
		return status === 'elsewhere' || status === 'never_run' ? '—' : 'never ran';
	}
	const by = job.last_trigger !== 'manual' ? '' : running ? ' · by hand' : ' · started by hand';
	// A run stamped later than now (clock skew, a stale clock) reads as just now, never "in 2h".
	const startedMs = parseIso(startedIso)?.getTime() ?? now;
	const when = startedMs > now ? 'just now' : relativeTime(startedIso, now);
	return `${running ? 'started' : 'ran'} ${when}${by}`;
}

/** "41 in a row since 8 Nov, 23:33"; a run under way shows its own start instead. */
function streakLine(job: ScheduledJob, status: JobStatus, timeZone: string): string | null {
	const since = parseIso(job.repeated?.since);
	if (!job.repeated || !since || !ATTENTION.includes(status)) return null;
	const ms = since.getTime();
	const month = since.toLocaleDateString('en-GB', { timeZone, month: 'short' });
	return `${job.repeated.times} in a row since ${zonedParts(ms, timeZone).day} ${month}, ${localClock(ms, timeZone)}`;
}

function nextLine(job: ScheduledJob, status: JobStatus, ctx: RowContext): string {
	if (status === 'unavailable') return 'no scripts folder here';
	if (status === 'elsewhere') return '';
	if (status === 'off') return 'not scheduled';
	const next = parseIso(job.next_run_at);
	const due = next !== null && next.getTime() - ctx.now <= 999;
	if ((status === 'running' || status === 'queued') && due) return 'next after this run';
	if (!next) return 'next —';
	if (due) return 'due now';
	const rel = relativeTime(job.next_run_at, ctx.now);
	const clock = localClock(next.getTime(), ctx.timeZone);
	if (job.window?.period === 'week') {
		return `next ${zonedParts(next.getTime(), ctx.timeZone).weekday} ${clock} · ${rel}`;
	}
	return `next ${clock} · ${rel}`;
}

function statusTip(job: ScheduledJob, status: JobStatus, ctx: RowContext): string {
	switch (status) {
		case 'ok':
			return 'The last run succeeded and none is late.';
		case 'failing':
			return job.detail || 'The last run failed.';
		case 'overdue':
			return job.detail || 'A scheduled run is late.';
		case 'alarm':
			return (
				alarmLines(job.detail)
					.map((alarm) => alarm.text)
					.join('\n') || 'The last run raised an alarm.'
			);
		case 'unavailable':
			return job.detail || 'This mike has no scripts folder to run the job from.';
		case 'never_run':
			return 'No run recorded yet.';
		case 'running': {
			const since = parseIso(job.running_since ?? job.last_started_at);
			return since
				? `Running since ${localClock(since.getTime(), ctx.timeZone)} ${zoneName(ctx.timeZone, ctx.now)}.`
				: 'Running now.';
		}
		case 'queued':
			return 'Asked to run; it starts within a few seconds.';
		case 'off':
			return 'Turned off. It does not run on its schedule.';
		case 'elsewhere': {
			const owner = ownerName(job);
			return owner
				? `${owner} runs this job; this one does not.`
				: 'Another machine runs this job; this one does not.';
		}
	}
}

function ownerName(job: ScheduledJob): string | null {
	if (!job.owner_machine_name && !job.owner_machine_uuid) return null;
	return machineLabel(job.owner_machine_name, job.owner_machine_uuid);
}

function runTip(job: ScheduledJob, status: JobStatus): string {
	const owner = status === 'elsewhere' ? ownerName(job) : null;
	return owner ? `${owner} runs this job. Run it from ${owner}'s mike.` : RUN_TIP[status];
}

const RUN_TIP: Record<JobStatus, string> = {
	running: 'Already running.',
	queued: 'Already asked; it starts shortly.',
	off: 'Turned off. Turn it on with the switch to run it.',
	elsewhere: "Another machine runs this job. Run it from that machine's mike.",
	unavailable: 'This mike has no job scripts to run it with.',
	failing: 'Runs this job once now. Its schedule does not change.',
	overdue: 'Runs this job once now. Its schedule does not change.',
	alarm: 'Runs this job once now. Its schedule does not change.',
	never_run: 'Runs this job once now. Its schedule does not change.',
	ok: 'Runs this job once now. Its schedule does not change.'
};

const RUN_BLOCKED: readonly JobStatus[] = ['running', 'queued', 'off', 'elsewhere', 'unavailable'];

function laneTone(status: JobStatus): LaneTone {
	switch (status) {
		case 'unavailable':
		case 'off':
			return 'hollow';
		case 'running':
			return 'live';
		case 'failing':
			return 'danger';
		case 'overdue':
		case 'alarm':
		case 'never_run':
			return 'warning';
		default:
			return 'neutral';
	}
}

/** A leased job's role status, or an unleased job's worker status on this machine. */
function jobWorkerMark(job: ScheduledJob): WorkerMark | null {
	return job.role_status !== null
		? roleMark(job.role_status)
		: workerMark(job.worker_status, job.worker_status_reason);
}

/** The worker mark a row shows, or null; an off worker under a job that is itself off adds nothing. */
function rowWorker(mark: WorkerMark | null, status: JobStatus): WorkerMark | null {
	if (mark === null || isHealthy(mark)) return null;
	if (mark.status === 'off') return status === 'off' ? null : { ...mark, word: 'worker off' };
	return mark;
}

/** Everything a row shows, derived once so its words never disagree. */
export function rowView(job: ScheduledJob, ctx: RowContext): RowView {
	const status = jobStatus(job, ctx);
	const look = STATUS_LOOK[status];
	const attention = ATTENTION.includes(status);
	const mark = jobWorkerMark(job);
	const worker = rowWorker(mark, status);
	const workerTip = mark !== null && isHealthy(mark) ? ` ${mark.tip}` : '';
	return {
		status,
		icon: look.icon,
		word: status === 'elsewhere' ? (ownerName(job) ?? look.word) : look.word,
		tone: look.tone,
		spin: look.spin ?? false,
		statusTip: `${statusTip(job, status, ctx)}${workerTip}`,
		attention,
		lastRan: lastRanLine(job, status, ctx.now),
		streak: streakLine(job, status, ctx.timeZone),
		next: nextLine(job, status, ctx),
		runDisabled: RUN_BLOCKED.includes(status),
		runTip: runTip(job, status),
		// Running the job again does not settle an alarm; what the alarm is about does.
		runVariant: attention && status !== 'alarm' ? 'default' : 'outline',
		laneTone: laneTone(status),
		worker,
		alarms: alarmLines(job.detail)
	};
}

export const GROUP_ORDER = ['learning_and_memory', 'measurement', 'builds_and_tests'] as const;

export const GROUP_LABEL: Record<ScheduledJobGroup | 'other', string> = {
	learning_and_memory: 'Learning and memory',
	measurement: 'Measurement',
	builds_and_tests: 'Builds and tests',
	other: 'Other'
};

export interface JobGroup {
	key: ScheduledJobGroup | 'other';
	label: string;
	jobs: ScheduledJob[];
}

/** An immutable order: where the window starts on the axis, then label, then id. */
export function compareJobs(a: ScheduledJob, b: ScheduledJob): number {
	const byStart = windowStart(a.window) - windowStart(b.window);
	if (byStart !== 0 && Number.isFinite(byStart)) return byStart;
	const aNone = !Number.isFinite(windowStart(a.window));
	const bNone = !Number.isFinite(windowStart(b.window));
	if (aNone !== bNone) return aNone ? 1 : -1;
	return a.label.localeCompare(b.label) || a.id.localeCompare(b.id);
}

/** Groups in a fixed order; a job with no or an unknown group goes last, under Other. */
export function groupJobs(jobs: readonly ScheduledJob[]): JobGroup[] {
	const known = new Set<string>(GROUP_ORDER);
	const keys: (ScheduledJobGroup | 'other')[] = [...GROUP_ORDER, 'other'];
	return keys
		.map((key) => ({
			key,
			label: GROUP_LABEL[key],
			jobs: jobs
				.filter((job) => (key === 'other' ? !known.has(job.group ?? '') : job.group === key))
				.sort(compareJobs)
		}))
		.filter((group) => group.jobs.length > 0);
}

/**
 * The cause the server names for a run that did not happen, as one fix line: "this machine's mike binary and
 * the database schema differ; redeploy this machine (...)" becomes "Fix: redeploy this machine; its mike
 * binary and the database schema differ". Null when the detail names no cause.
 */
export function namedCauseFix(job: Pick<ScheduledJob, 'detail'>): string | null {
	const found = /did not run because ([^;]+); ([^(;]+?) \(/.exec(job.detail ?? '');
	if (found === null) return null;
	const reason = (found[1] ?? '').trim().replace(/^this machine's /, 'its ');
	return `Fix: ${(found[2] ?? '').trim()}; ${reason}`;
}

/** The server's how-to names "the detail", which a row no longer shows; its alarm lines are in Output. */
export function fixText(fix: string): string {
	return fix.replace(/\bin the detail\b/g, 'in Output');
}
