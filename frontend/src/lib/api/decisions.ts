import { ApiError } from '$lib/api';
import { cachedGet } from '$lib/stores/cache/apiCache.svelte';

export type DecisionMode = 'off' | 'shadow' | 'on';

export interface DecisionLayer {
	on: boolean;
	reason: string | null;
}

export interface PointCounts {
	point: string;
	calls: number;
	applied_on: number;
	fail_open: number;
	schema_errors: number;
	refused: number;
	question_refusals: number;
	cost_usd: number;
	latency_p50_ms: number | null;
	latency_p95_ms: number | null;
	labelled: number;
	labelled_last_7d: number;
}

export interface PointScore {
	counts: PointCounts;
	auroc: number | null;
	labels_per_day: number;
	labels_short: number;
	applied_labelled: number;
	applied_right: number;
	applied_precision_lower: number | null;
	findings: string[];
}

export type LabelWriter =
	'operator' | 'git' | 'session' | 'code' | 'claude' | 'jev' | 'mixed' | 'unknown';

/** What one answerer did at a point in one week. `week` is the Monday, as a plain date. */
export interface AnswererWeek {
	answerer: string;
	week: string;
	calls: number;
	latency_p50_ms: number | null;
	writers: Partial<Record<LabelWriter, number>>;
	checked: number;
	checked_right: number;
	labelled: number;
	labelled_right: number;
	unsure: number;
	unsure_right: number;
}

/**
 * What Jev or the local model answered in one week to whether a turn was corrected, over the turns
 * both answered. `week` is the Monday, as a plain date.
 */
export interface LocalAnswerWeek {
	answerer: string;
	week: string;
	answered: number;
	/** Turns whose verdict took this answer. Absent from a server older than the first move. */
	decided?: number;
	latency_p50_ms: number | null;
	checked: number;
	checked_right: number;
	unsure: number;
	unsure_right: number;
}

/** Part of a point's answer handed from one answerer to another. The figures are all there or all null. */
export interface DecisionMove {
	part: string;
	from_answerer: string;
	to_answerer: string;
	labels: number | null;
	from_right: number | null;
	to_right: number | null;
	difference_low: number | null;
	difference_high: number | null;
	source: string;
	moved_at: string;
	/** False once somebody else decides this part again. */
	in_force: boolean;
	/** Who answers the turn's other questions now. Absent from a server that knew only Jev. */
	judge?: string;
}

/** Lessons Jev held back that were sent anyway in one week. */
export interface LessonHoldsWeek {
	week: string;
	let_through: number;
	judged: number;
	right: number;
}

export interface DecisionPointRow {
	point: string;
	label: string | null;
	area: string;
	mode: string;
	mode_source: string;
	score: PointScore | null;
	/** Absent from a server older than the weekly figures, as are `weeks` and `lesson_holds`. */
	weekly?: AnswererWeek[];
	/** Absent from a server older than the local answers, and empty where no local model answered. */
	local_answers?: LocalAnswerWeek[];
	/** The newest move of each part. Absent from a server older than the first move. */
	moves?: DecisionMove[];
}

export interface DecisionSpend {
	today_usd: number;
	ceiling_usd: number;
	reached: boolean;
}

export interface DecisionsCalibration {
	layer: DecisionLayer;
	spend?: DecisionSpend;
	window_days: number;
	last_loop_at: string | null;
	weeks?: string[];
	lesson_holds?: LessonHoldsWeek[];
	points: DecisionPointRow[];
}

export function modeSettingKey(point: string): string {
	return `decisions.${point}.mode`;
}

export function modeIsSetting(row: DecisionPointRow): boolean {
	return row.mode_source === 'setting';
}

export function offReason(layer: DecisionLayer): string {
	return (layer.reason ?? 'off').replace(/^off:\s*/, '');
}

export async function getDecisionsCalibration(): Promise<DecisionsCalibration> {
	const path = '/api/decisions/calibration';
	return cachedGet(path, async () => {
		const res = await fetch(path, { headers: { accept: 'application/json' } });
		if (!res.ok) {
			let message = `GET ${path} failed: ${res.status} ${res.statusText}`;
			try {
				const body = (await res.json()) as { error?: string };
				if (typeof body.error === 'string' && body.error.length > 0) message = body.error;
			} catch {
				// A body that is not JSON keeps the status line as the message.
			}
			throw new ApiError(message, res.status, path);
		}
		return (await res.json()) as DecisionsCalibration;
	});
}
