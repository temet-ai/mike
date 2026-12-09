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
			if (name) entries.push({ job: name, machine: null, heartbeatSeconds: null });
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

import { textReportsFailure } from '$lib/scheduledJobStatus';

export type JobStatus = 'failing' | 'ok' | 'elsewhere' | 'other';

export interface JobEntry {
	name: string;
	status: JobStatus;
	/** The machine that owns the job when it is not this one. */
	machine: string | null;
	/** Last finish time as an ISO instant, when the text carries one. */
	finishedAt: string | null;
	text: string;
	fix: string;
}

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
			fix: fixes.get(name) ?? ''
		};
	});
}

/** "104 s" becomes "1 min ago"; a day or more reads in days. */
export function formatHeartbeat(seconds: number): string {
	if (seconds < 90) return `${seconds} s ago`;
	if (seconds < 5400) return `${Math.round(seconds / 60)} min ago`;
	if (seconds < 172800) return `${Math.round(seconds / 3600)} h ago`;
	return `${Math.round(seconds / 86400)} d ago`;
}

/** A heartbeat older than ten minutes is the row worth noticing. */
export const STALE_HEARTBEAT_SECONDS = 600;
