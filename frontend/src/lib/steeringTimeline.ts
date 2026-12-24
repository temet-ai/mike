import type { SessionEvaluationRow, SessionSteeringRow } from '$lib/api/steering';

export interface TimelineEntry {
	key: string;
	row: SessionSteeringRow;
	evaluation: SessionEvaluationRow | null;
	at: string;
	order: number;
}

export type OutcomeTone = 'correct' | 'wrong';

export interface OutcomePhrase {
	text: string;
	tone: OutcomeTone;
}

export const OUTCOME_TIP = 'The labeller judged the nudge right or wrong.';

export function outcomePhrase(evaluation: SessionEvaluationRow | null): OutcomePhrase | null {
	const label = evaluation?.outcome_label ?? null;
	if (label !== 'right' && label !== 'wrong') return null;
	return label === 'right'
		? { text: 'sent right', tone: 'correct' }
		: { text: 'sent wrong', tone: 'wrong' };
}

function newestFirst(a: TimelineEntry, b: TimelineEntry): number {
	if (a.at !== b.at) return a.at < b.at ? 1 : -1;
	return b.order - a.order;
}

export function mergeTimeline(
	rows: readonly SessionSteeringRow[],
	evaluations: readonly SessionEvaluationRow[]
): TimelineEntry[] {
	const byUuid = new Map(evaluations.map((e) => [e.uuid, e]));
	return rows
		.map((row) => ({
			key: `i${row.intervention_id}`,
			row,
			evaluation: row.evaluation_uuid ? (byUuid.get(row.evaluation_uuid) ?? null) : null,
			at: row.created_at,
			order: row.intervention_id
		}))
		.sort(newestFirst);
}
