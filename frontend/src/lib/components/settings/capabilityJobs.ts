import { REMOVED_LEASE_JOBS } from './leaseJobNames';

/**
 * The capability API reports "LLM worker ownership" and "Scheduled jobs" as one text each. These helpers
 * split that text into one entry per job so the page can show a row per job and keep the raw text behind
 * a disclosure. Text that does not match the expected shape yields no entries and the row falls back to it.
 */

export interface LeaseEntry {
	job: string;
	/** First eight characters of the machine id; `null` for the machine that answered. */
	machine: string | null;
	/** Seconds since the holder's last heartbeat; `null` for the machine that answered. */
	heartbeatSeconds: number | null;
}

const OTHER_HOLDER = /([a-z0-9_]+) \(machine ([0-9a-f-]+), last heartbeat (\d+) s ago\)/g;

export function parseLeaseDetail(detail: string): LeaseEntry[] {
	const own = /^Machine [0-9a-f-]+ holds ([^.]+)\./.exec(detail);
	const entries: LeaseEntry[] = [];
	if (own) {
		for (const job of own[1]!.split(',')) {
			const name = job.trim();
			if (name && name !== 'no role')
				entries.push({ job: name, machine: null, heartbeatSeconds: null });
		}
	}
	for (const match of detail.matchAll(OTHER_HOLDER)) {
		entries.push({
			job: match[1]!,
			machine: match[2]!.slice(0, 8),
			heartbeatSeconds: Number(match[3])
		});
	}
	return entries;
}

import {
	alarmLines,
	textReportsAlarm,
	textReportsFailure,
	type AlarmLine
} from '$lib/scheduledJobStatus';

export type JobStatus = 'failing' | 'alarm' | 'ok' | 'elsewhere' | 'not_admitted' | 'other';

export interface JobEntry {
	name: string;
	status: JobStatus;
	/** The machine that owns the job when it is not this one. */
	machine: string | null;
	/** Last finish time as an ISO instant, when the text carries one. */
	finishedAt: string | null;
	text: string;
	/** The alarms the last run raised, in the job's own words. */
	alarms: AlarmLine[];
	fix: string;
}

const NOT_ADMITTED = 'This machine may not run this job now';

function splitEntries(text: string): Array<{ name: string; text: string }> {
	return text
		.split(' | ')
		.map((part) => {
			const colon = part.indexOf(': ');
			return colon > 0
				? { name: part.slice(0, colon), text: part.slice(colon + 2) }
				: { name: '', text: part };
		})
		.filter((entry) => entry.name !== '');
}

export function parseJobsDetail(detail: string, fix: string): JobEntry[] {
	const fixes = new Map(splitEntries(fix).map((entry) => [entry.name, entry.text]));
	return splitEntries(detail).map(({ name, text }) => {
		const machine = /^Machine ([0-9a-f-]+) owns this job/.exec(text)?.[1]?.slice(0, 8) ?? null;
		const finished = /finished (\d{4}-\d{2}-\d{2}) (\d{2}:\d{2}) UTC/.exec(text);
		const status: JobStatus = machine
			? 'elsewhere'
			: text.startsWith(NOT_ADMITTED)
				? 'not_admitted'
				: textReportsAlarm(text)
					? 'alarm'
					: textReportsFailure(text)
						? 'failing'
						: /succeeded/.test(text)
							? 'ok'
							: 'other';
		return {
			name,
			status,
			machine,
			finishedAt: finished ? `${finished[1]}T${finished[2]}:00Z` : null,
			text,
			alarms: alarmLines(text),
			fix: fixes.get(name) ?? ''
		};
	});
}

/** An age in its largest fitting unit: 104 seconds is "2 min"; two days or more reads in days. */
export function formatAge(seconds: number): string {
	if (seconds < 90) return `${Math.round(seconds)} s`;
	if (seconds < 5400) return `${Math.round(seconds / 60)} min`;
	if (seconds < 172800) return `${Math.round(seconds / 3600)} h`;
	return `${Math.round(seconds / 86400)} d`;
}

export function formatHeartbeat(seconds: number): string {
	return `${formatAge(seconds)} ago`;
}

const ROLE_PROBLEMS: Readonly<Record<string, string>> = {
	'held by nobody': 'No holder',
	'lease expired': 'Lease expired',
	'holder down': 'Machine down',
	'not admitted': 'Not admitted',
	stopped: 'Worker stopped',
	retired: 'Retired'
};

const ROLES_NOT_KNOWN = /Role status is (not known; .+?)\.?$/;

/**
 * `reasons` holds the server's own words for the roles in `problems` that carry them in brackets.
 * `notKnown` is when the roles were last read, while their status is not known; `null` otherwise.
 */
export function leaseReport(detail: string) {
	const problems = new Map<string, string>();
	const reasons = new Map<string, string>();
	const notKnown = ROLES_NOT_KNOWN.exec(detail)?.[1] ?? null;
	const status = detail.split('Role status: ')[1];
	for (const part of status?.replace(/\.$/, '').split('; ') ?? []) {
		const match = /^([a-z0-9_]+) is ([a-z ]+?)(?: \((.+)\))?$/s.exec(part);
		if (!match) continue;
		const [, job, role, reason] = match;
		if (job && role && !REMOVED_LEASE_JOBS.has(job)) {
			problems.set(job, ROLE_PROBLEMS[role] ?? role);
			if (reason) reasons.set(job, reason);
		}
	}
	const entries = parseLeaseDetail(detail).filter(
		({ job }) => !REMOVED_LEASE_JOBS.has(job) && !problems.has(job)
	);
	return { entries, problems, reasons, notKnown };
}
