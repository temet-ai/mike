import type { ScheduledJob, ScheduledJobWindow } from '$lib/api/scheduledJobs';
import { raisedAlarm } from '$lib/scheduledJobStatus';
import { formatSastStamp, parseIso } from '$lib/time';

/** Every time on Home reads on the South African clock. */
export const SAST_ZONE = 'Africa/Johannesburg';

/** The axis runs from 12:00 UTC to 12:00 UTC (14:00 to 14:00 SAST), so the nightly chain sits unbroken in the middle. */
export const AXIS_START_MIN = 12 * 60;
const DAY_MIN = 24 * 60;
const HOUR_MS = 3_600_000;

export const AXIS_TICKS_WIDE = [12, 15, 18, 21, 0, 3, 6, 9, 12];
export const AXIS_TICKS_NARROW = [12, 18, 0, 6, 12];

/** A stretch of the axis, in percent of its width. */
export interface Segment {
	left: number;
	width: number;
}

const pad2 = (n: number): string => String(n).padStart(2, '0');
export const clock = (hour: number, minute: number): string => `${pad2(hour)}:${pad2(minute)}`;

/** Gridlines every three hours across the axis, in percent; the fifth is 00:00 UTC. */
export const GRID_PERCENTS = [0, 12.5, 25, 37.5, 50, 62.5, 75, 87.5, 100];

/** Where the current moment sits on the axis, in percent. */
export function nowPercent(now: number): number {
	const d = new Date(now);
	return axisPercent(d.getUTCHours() * 60 + d.getUTCMinutes() + d.getUTCSeconds() / 60);
}

/** Position on the axis, in percent, of a UTC time of day in minutes. */
export function axisPercent(minuteOfDay: number): number {
	return (((((minuteOfDay - AXIS_START_MIN) % DAY_MIN) + DAY_MIN) % DAY_MIN) / DAY_MIN) * 100;
}

/** A span from a UTC time of day, split in two where it crosses the 12:00 UTC seam. */
export function spanSegments(startMin: number, durationMin: number): Segment[] {
	const left = axisPercent(startMin);
	const width = (Math.min(Math.max(durationMin, 0), DAY_MIN) / DAY_MIN) * 100;
	if (left + width <= 100 + 1e-9) return [{ left, width }];
	return [
		{ left, width: 100 - left },
		{ left: 0, width: left + width - 100 }
	];
}

export type WindowShape =
	| { kind: 'bar'; segments: Segment[]; weekday: string | null }
	| { kind: 'ticks'; ticks: number[] }
	| { kind: 'none' };

/** The first and last hour of a window, in window order. */
function windowEnds(window: ScheduledJobWindow): [number, number] {
	return [window.hours_utc[0] ?? 0, window.hours_utc[window.hours_utc.length - 1] ?? 0];
}

function tickMinutes(window: ScheduledJobWindow): number[] {
	return window.hours_utc.map((h) => h * 60 + window.minute);
}

/** What to draw in the lane for a window. */
export function windowShape(window: ScheduledJobWindow | null): WindowShape {
	if (!window || window.hours_utc.length === 0) return { kind: 'none' };
	if (window.period === 'hour') {
		return { kind: 'ticks', ticks: tickMinutes(window).map(axisPercent) };
	}
	const [first, last] = windowEnds(window);
	const start = first * 60 + window.minute;
	const duration = ((((last + 1) * 60 - start) % DAY_MIN) + DAY_MIN) % DAY_MIN || DAY_MIN;
	return {
		kind: 'bar',
		segments: spanSegments(start, duration),
		weekday: window.period === 'week' ? window.weekday : null
	};
}

/** The stretches that light up while a lane is hovered; a tick widens to its hour. */
export function hoverSegments(window: ScheduledJobWindow | null): Segment[] {
	if (!window || window.hours_utc.length === 0) return [];
	const shape = windowShape(window);
	if (shape.kind === 'bar') return shape.segments;
	return tickMinutes(window).flatMap((m) => spanSegments(m, 60));
}

/** Where a window starts on the axis, in percent; Infinity for none. Orders jobs in a group. */
export function windowStart(window: ScheduledJobWindow | null): number {
	const shape = windowShape(window);
	if (shape.kind === 'bar') return shape.segments[0]?.left ?? Number.POSITIVE_INFINITY;
	if (shape.kind === 'ticks') return Math.min(...shape.ticks);
	return Number.POSITIVE_INFINITY;
}

export interface ZonedParts {
	year: number;
	month: number;
	day: number;
	hour: number;
	minute: number;
	second: number;
	weekday: string;
}

const formatters = new Map<string, Intl.DateTimeFormat>();

function formatter(timeZone: string): Intl.DateTimeFormat {
	let f = formatters.get(timeZone);
	if (!f) {
		try {
			f = new Intl.DateTimeFormat('en-GB', {
				timeZone,
				hourCycle: 'h23',
				weekday: 'short',
				year: 'numeric',
				month: '2-digit',
				day: '2-digit',
				hour: '2-digit',
				minute: '2-digit',
				second: '2-digit'
			});
		} catch {
			f = formatter('UTC');
		}
		formatters.set(timeZone, f);
	}
	return f;
}

export function zonedParts(ms: number, timeZone: string): ZonedParts {
	const parts = formatter(timeZone).formatToParts(new Date(ms));
	const num = (type: string): number => Number(parts.find((p) => p.type === type)?.value ?? 0);
	return {
		year: num('year'),
		month: num('month'),
		day: num('day'),
		hour: num('hour'),
		minute: num('minute'),
		second: num('second'),
		weekday: parts.find((p) => p.type === 'weekday')?.value ?? ''
	};
}

export function localClock(ms: number, timeZone: string): string {
	const p = zonedParts(ms, timeZone);
	return clock(p.hour, p.minute);
}

/** The zone's offset from UTC at that moment, in minutes. */
export function offsetMinutes(ms: number, timeZone: string): number {
	const p = zonedParts(ms, timeZone);
	const asUtc = Date.UTC(p.year, p.month - 1, p.day, p.hour, p.minute);
	return Math.round((asUtc - Math.floor(ms / 60_000) * 60_000) / 60_000);
}

/** "UTC+2", "UTC-3:30", "UTC+0". */
export function offsetLabel(minutes: number): string {
	const sign = minutes < 0 ? '-' : '+';
	const abs = Math.abs(minutes);
	const h = Math.floor(abs / 60);
	const m = abs % 60;
	return `UTC${sign}${h}${m ? `:${pad2(m)}` : ''}`;
}

/** The moment of a UTC time of day on the UTC date of `now`. */
function atUtc(now: number, hour: number, minute: number): number {
	const d = new Date(now);
	return Date.UTC(d.getUTCFullYear(), d.getUTCMonth(), d.getUTCDate(), hour, minute);
}

/** "SAST" for the South African zone, the offset ("UTC+1") for any other. */
export function zoneName(timeZone: string, now: number): string {
	return timeZone === SAST_ZONE ? 'SAST' : offsetLabel(offsetMinutes(now, timeZone));
}

export interface AxisLabel {
	label: string;
	percent: number;
}

export function axisLabels(now: number, timeZone: string, ticks: readonly number[]): AxisLabel[] {
	return ticks.map((hour, i) => ({
		label: pad2(zonedParts(atUtc(now, hour, 0), timeZone).hour),
		percent: (i / (ticks.length - 1)) * 100
	}));
}

/** Times quoted in a job's own text ("2026-12-04 03:30 UTC") on the South African clock. */
export function sastText(text: string): string {
	return text.replace(
		/(\d{4}-\d{2}-\d{2}) (\d{2}:\d{2})(?::\d{2})? UTC/g,
		(_, date: string, time: string) => formatSastStamp(`${date}T${time}:00Z`)
	);
}

function listJoin(items: readonly string[]): string {
	if (items.length <= 1) return items.join('');
	const lastIndex = items.length - 1;
	return `${items.filter((_, i) => i < lastIndex).join(', ')} and ${items[lastIndex] ?? ''}`;
}

/** "22:30–05:30 SAST" for a window. */
export function windowRange(window: ScheduledJobWindow, now: number, timeZone: string): string {
	const [first, last] = windowEnds(window);
	const endMinute = window.period === 'hour' ? window.minute : 59;
	const from = localClock(atUtc(now, first, window.minute), timeZone);
	const to = localClock(atUtc(now, last, endMinute), timeZone);
	return `${from}–${to} ${zoneName(timeZone, now)}`;
}

function describeWindow(window: ScheduledJobWindow, now: number, timeZone: string): string {
	const zone = zoneName(timeZone, now);
	const [first, last] = windowEnds(window);
	const at = (h: number, m: number): string => localClock(atUtc(now, h, m), timeZone);
	if (window.period === 'hour') {
		if (window.hours_utc.length <= 4) {
			const times = window.hours_utc.map((h) => at(h, window.minute));
			return `Starts at ${listJoin(times)} ${zone}.`;
		}
		return `Starts hourly at :${pad2(window.minute)} from ${at(first, window.minute)} to ${at(last, window.minute)} ${zone}.`;
	}
	const when = window.period === 'week' ? `on ${weekdayName(window.weekday)}` : 'a day';
	return `Starts once ${when} between ${at(first, window.minute)} and ${at(last, 59)} ${zone}.`;
}

const WEEKDAYS: Record<string, string> = {
	Mon: 'Monday',
	Tue: 'Tuesday',
	Wed: 'Wednesday',
	Thu: 'Thursday',
	Fri: 'Friday',
	Sat: 'Saturday',
	Sun: 'Sunday'
};
const weekdayName = (short: string | null): string =>
	(short && WEEKDAYS[short]) || short || 'a day';

export interface RunStrip {
	segments: Segment[];
	kind: 'live' | 'complete' | 'alarm' | 'error';
}

function minuteOfDay(ms: number): number {
	const d = new Date(ms);
	return d.getUTCHours() * 60 + d.getUTCMinutes() + d.getUTCSeconds() / 60;
}

/** How the last run ended; one that left no exit code did not finish. */
function runEnd(job: ScheduledJob): RunStrip['kind'] {
	if (raisedAlarm(job)) return 'alarm';
	return job.last_exit_code === 0 ? 'complete' : 'error';
}

/** The run inside the 24 hours before `now`, as a strip on the axis; null when there is none. */
export function runStrip(job: ScheduledJob, now: number): RunStrip | null {
	const running = job.running_since !== null || job.state === 'running';
	const start = parseIso(
		running ? (job.running_since ?? job.last_started_at) : job.last_started_at
	);
	if (!start) return null;
	const startMs = start.getTime();
	if (startMs > now || now - startMs > 24 * HOUR_MS) return null;
	const finished = parseIso(job.last_finished_at);
	const endMs = running ? now : (finished?.getTime() ?? startMs);
	const duration = Math.max(0, (endMs - startMs) / 60_000);
	return {
		segments: spanSegments(minuteOfDay(startMs), duration),
		kind: running ? 'live' : runEnd(job)
	};
}

/** The lane's accessible text, also shown in its tooltip. */
export function describeLane(job: ScheduledJob, now: number, timeZone: string): string {
	if (!job.window || job.window.hours_utc.length === 0) return 'No schedule window reported.';
	const head = describeWindow(job.window, now, timeZone);
	const zone = zoneName(timeZone, now);
	const by =
		job.last_trigger === 'manual'
			? ', by hand'
			: job.last_trigger === 'schedule'
				? ', on schedule'
				: '';
	const strip = runStrip(job, now);
	if (!strip) return `${head} No run in the last 24 hours.`;
	if (strip.kind === 'live') {
		const since = parseIso(job.running_since ?? job.last_started_at);
		return `${head} Running since ${localClock(since?.getTime() ?? now, timeZone)} ${zone}${by}.`;
	}
	const start = parseIso(job.last_started_at);
	const finished = parseIso(job.last_finished_at);
	const startText = localClock(start?.getTime() ?? now, timeZone);
	const span = finished ? `${startText}–${localClock(finished.getTime(), timeZone)}` : startText;
	const exit = job.last_exit_code === null ? '' : `, exit ${job.last_exit_code}`;
	const end = strip.kind === 'alarm' ? ', raised an alarm' : exit;
	return `${head} Last run ${span} ${zone}${by}${end}.`;
}
