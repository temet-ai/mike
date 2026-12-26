import type { WindowDays } from '$lib/api/decisions';
import { parseIso } from '$lib/time';

/** Shown for a field this mike does not send. A value of zero, or none in the window, never reads like this. */
export const NO_VALUE = '—';

export function formatCount(value: number): string {
	return value.toLocaleString('en-GB');
}

export function formatMs(value: number | null | undefined): string {
	if (value === null || value === undefined) return NO_VALUE;
	return value < 1 ? '<1 ms' : `${formatCount(Math.round(value))} ms`;
}

/** A probability in whole percent. The ends are kept for a certain answer: 0.002 is not 0%. */
export function formatProbability(value: number): string {
	if (value <= 0) return '0%';
	if (value >= 1) return '100%';
	const percent = Math.round(value * 100);
	if (percent < 1) return '<1%';
	return percent > 99 ? '>99%' : `${percent}%`;
}

/** A difference between two shares, in points: 0.02 is "+2". */
export function formatPoints(value: number): string {
	const rounded = Number((value * 100).toFixed(1));
	return rounded > 0 ? `+${rounded}` : `${rounded}`;
}

export const WINDOWS: readonly { value: WindowDays; label: string }[] = [
	{ value: 1, label: '24 hours' },
	{ value: 7, label: '7 days' },
	{ value: 28, label: '28 days' }
];

export const DEFAULT_DAYS: WindowDays = 7;

export function windowOf(raw: string | null): WindowDays {
	return WINDOWS.find((w) => String(w.value) === raw)?.value ?? DEFAULT_DAYS;
}

export function windowLabel(days: WindowDays): string {
	return WINDOWS.find((w) => w.value === days)?.label ?? `${days} days`;
}

const part = (date: Date, options: Intl.DateTimeFormatOptions) =>
	new Intl.DateTimeFormat('en-GB', options).format(date).replace('Sept', 'Sep');

const clockOf = (date: Date) => part(date, { hour: '2-digit', minute: '2-digit', hour12: false });
const dayOf = (date: Date) => part(date, { day: 'numeric', month: 'short' });

/** "15 Nov", with the year when it is not this one. */
export function formatDay(iso: string | null | undefined, now: number = Date.now()): string {
	const date = parseIso(iso);
	if (date === null) return NO_VALUE;
	return date.getFullYear() === new Date(now).getFullYear() ? dayOf(date) : formatDate(iso);
}

/** "15 Nov 2026" */
export function formatDate(iso: string | null | undefined): string {
	const date = parseIso(iso);
	return date === null ? NO_VALUE : `${dayOf(date)} ${date.getFullYear()}`;
}

/** "26 Dec 19:12" */
export function formatMoment(iso: string | null | undefined): string {
	const date = parseIso(iso);
	return date === null ? NO_VALUE : `${dayOf(date)} ${clockOf(date)}`;
}

/** "26 Dec 2026, 19:12:04" */
export function formatInstant(iso: string | null | undefined): string {
	const date = parseIso(iso);
	if (date === null) return NO_VALUE;
	const clock = part(date, {
		hour: '2-digit',
		minute: '2-digit',
		second: '2-digit',
		hour12: false
	});
	return `${formatDate(iso)}, ${clock}`;
}

const ISO_TIME = /\b\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:Z|[+-]\d{2}:?\d{2})/g;

/** A text with every ISO time in it written as the reader's own time, like the times around it. */
export function localTimes(text: string): string {
	return text.replace(ISO_TIME, (iso) => (parseIso(iso) === null ? iso : formatInstant(iso)));
}

/** Whether a text holds a time that `localTimes` would write in another way. */
export const hasTime = (text: string) => localTimes(text) !== text;

/** The first letter as a capital. Reasons are stored as parts of a sentence. */
export function capital(text: string): string {
	return text.charAt(0).toUpperCase() + text.slice(1);
}

/** Text of any stored value: words as they are, everything else as JSON. */
export function textOf(value: unknown): string {
	return typeof value === 'string' ? value : (JSON.stringify(value, null, 2) ?? '');
}

/** The parts that say the thing itself. They come first and without their name. */
const MAIN_PARTS: readonly string[] = ['question', 'what'];

const asSentence = (text: string) => (/[.!?:]$/.test(text) ? text : `${text}.`);

/**
 * A text in a question as one paragraph, with its times in local time. A text stored in parts starts with
 * the question or the meaning, and the other parts follow with their names: "Examples: “yes”, “now deploy it”."
 */
export function questionText(value: unknown): string {
	if (value === null || value === undefined) return '';
	if (typeof value !== 'object' || Array.isArray(value)) return localTimes(textOf(value));
	const parts = Object.entries(value);
	const isMain = ([name]: [string, unknown]) => MAIN_PARTS.includes(name);
	const words = (part: unknown) =>
		Array.isArray(part) ? part.map((one) => `“${textOf(one)}”`).join(', ') : textOf(part);
	const sentences = [
		...parts.filter(isMain).map(([, part]) => words(part)),
		...parts
			.filter((part) => !isMain(part))
			.map(([name, part]) => `${capital(name.replaceAll('_', ' '))}: ${words(part)}`)
	];
	return localTimes(sentences.map(asSentence).join(' '));
}
