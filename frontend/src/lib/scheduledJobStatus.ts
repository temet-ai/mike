import type { ResolvedPathname } from '$app/types';
import { projectHref } from '$lib/projectHref';
import { resolveAppPath } from '$lib/resolveHref';

/*
 * The one rule for how a scheduled job's last run went, shared by Home's Scheduled jobs panel and
 * Settings' Capability status. A run that did not start or did not finish its work is failing, and the
 * server says so. A run that did its work and exited with a code of its own raised an alarm: the job is
 * healthy and found something to look at.
 */

interface JobRun {
	state: string;
	last_exit_code: number | null;
}

export function lastRunFailed(job: JobRun): boolean {
	return job.state === 'failing';
}

export function raisedAlarm(job: JobRun): boolean {
	return !lastRunFailed(job) && job.last_exit_code !== null && job.last_exit_code !== 0;
}

const ALARM_DETAIL =
	/^The latest run, finished [^,]+, raised an alarm \(exit code \d+\) and still wrote its report\.(?: Alarm output: (.*))?/s;

/** The same rule over the server's text for one job. An alarm's own words can speak of a failure. */
export function textReportsAlarm(text: string): boolean {
	return ALARM_DETAIL.test(text);
}

export function textReportsFailure(text: string): boolean {
	return !textReportsAlarm(text) && /failed|exited with code [1-9]/.test(text);
}

export interface AlarmLine {
	/** The alarm in the job's own words. */
	text: string;
	/** What it is about and the page that shows it; null when no page does. */
	about: { label: string; href: ResolvedPathname } | null;
}

/** A file the learning promotion generates: its project's folder, its kind, and its rules file or skill. */
const GENERATED_FILE = /(\/.+)\/\.(?:claude|codex)\/(rules|skills)\/([^\s:/]+)/;

const SUBJECTS: readonly (readonly [RegExp, string, string])[] = [
	[/^filter rule "/, 'filter rules', '/filter/workbench'],
	[/^cache re-write rate/, 'prompt cache', '/diagnostics/prompt-cache'],
	[/^mean context/, 'sessions', '/sessions'],
	[/^eval:|about mike's own judges/, 'workers', '/settings/workers']
];

function alarmSubject(text: string): AlarmLine['about'] {
	const [, folder, kind, name] = GENERATED_FILE.exec(text) ?? [];
	if (folder && name) {
		const page = kind === 'skills' ? '/skills' : `/${projectHref(null, folder)}`;
		return { label: name, href: resolveAppPath(page) };
	}
	const known = SUBJECTS.find(([pattern]) => pattern.test(text));
	return known ? { label: known[1], href: resolveAppPath(known[2]) } : null;
}

/** The alarms a run raised, from the server's detail; none for any other text. */
export function alarmLines(detail: string): AlarmLine[] {
	return (ALARM_DETAIL.exec(detail)?.[1] ?? '')
		.split('; ')
		.filter((text) => text !== '' && !text.startsWith('full report: '))
		.map((text) => ({ text, about: alarmSubject(text) }));
}
