import type { FailingPass, FailureReason, RepeatedFailure, RepeatedReason } from '$lib/api/state';

/** Reasons that share how the run ended, how often and since when: one line of a failure's row. */
export interface FailureLine {
	/** "Scheduled passes" or "Event passes"; null for a job. */
	pass: string | null;
	/** Null when the latest failure gave none of the repeated reasons. */
	times: number | null;
	since: string | null;
	last_at: string | null;
	ended: string | null;
	texts: string[];
}

const PASS_WORDS = { scheduled: 'Scheduled passes', event: 'Event passes' } as const;

function passLines(pass: FailingPass): FailureLine[] {
	const words = pass.pass === null ? null : PASS_WORDS[pass.pass];
	const lines: FailureLine[] = [];
	const add = (reason: FailureReason, repeated: RepeatedReason | null): void => {
		const line = {
			pass: words,
			times: repeated?.times ?? null,
			since: repeated?.since ?? null,
			last_at: repeated?.last_at ?? pass.last_at,
			ended: reason.ended ?? null
		};
		const same = lines.find(
			(l) =>
				l.times === line.times &&
				l.since === line.since &&
				l.last_at === line.last_at &&
				l.ended === line.ended
		);
		if (same) same.texts.push(reason.text);
		else lines.push({ ...line, texts: [reason.text] });
	};
	for (const reason of pass.reasons) add(reason, reason);
	for (const reason of pass.differing_latest) add(reason, null);
	return lines;
}

export function failureLines(failure: RepeatedFailure): FailureLine[] {
	return failure.passes.flatMap(passLines);
}

/** Jobs first, then by name and machine: an order no later failure changes. */
export function inOrder(failures: readonly RepeatedFailure[]): RepeatedFailure[] {
	return [...failures].sort(
		(a, b) =>
			a.kind.localeCompare(b.kind) ||
			a.name.localeCompare(b.name) ||
			(a.machine_name ?? '').localeCompare(b.machine_name ?? '') ||
			a.anchor.localeCompare(b.anchor)
	);
}

export interface FailureRow {
	failure: RepeatedFailure;
	/** False once a later read no longer names it; the row stays until the page is reloaded. */
	failing: boolean;
}

/** The rows of a first read or a Reload. */
export function failureRows(failures: readonly RepeatedFailure[]): FailureRow[] {
	return inOrder(failures).map((failure) => ({ failure, failing: true }));
}

/** What decides how tall a row is, apart from the words of its reasons. */
function shape(failure: RepeatedFailure): string {
	const lines = failureLines(failure).map((line) => [
		line.pass,
		line.times === null,
		line.ended,
		line.texts.length
	]);
	return JSON.stringify([lines, failure.report !== null, failure.report_path !== null]);
}

export interface Repainted {
	rows: FailureRow[];
	/** Failures that are new, or whose row has other lines now; they wait for the reader to ask. */
	waiting: number;
}

/** A poll repaints the rows already shown in their places, and adds no row and no line. */
export function repaintRows(
	rows: readonly FailureRow[],
	next: readonly RepeatedFailure[]
): Repainted {
	const fresh = new Map(next.map((failure) => [failure.anchor, failure]));
	let waiting = 0;
	const repainted = rows.map(({ failure }) => {
		const now = fresh.get(failure.anchor);
		fresh.delete(failure.anchor);
		if (now === undefined) return { failure, failing: false };
		if (shape(now) === shape(failure)) return { failure: now, failing: true };
		waiting += 1;
		return { failure, failing: true };
	});
	return { rows: repainted, waiting: waiting + fresh.size };
}
