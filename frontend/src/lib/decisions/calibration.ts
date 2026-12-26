import type { DecisionPointRow, PointScore } from '$lib/api/decisions';
import { wholePercent } from '$lib/components/ui/rate-cell/rate';

export const NO_VALUE = '—';

export interface WindowFact {
	label: string;
	value: string;
	tip?: string;
}

export function rowLabel(row: DecisionPointRow): string {
	return row.label ?? row.point;
}

export function matchesFilter(row: DecisionPointRow, query: string): boolean {
	const q = query.trim().toLowerCase();
	if (q === '') return true;
	return `${rowLabel(row)} ${row.point}`.toLowerCase().includes(q);
}

export function formatCount(value: number): string {
	return value.toLocaleString('en-GB');
}

export function formatSpend(usd: number): string {
	return `$${usd.toFixed(4)}`;
}

export function formatMs(value: number | null): string {
	if (value === null) return NO_VALUE;
	return value < 1 ? '<1 ms' : `${formatCount(Math.round(value))} ms`;
}

function share(part: number, calls: number): string {
	return calls > 0 ? `${formatCount(part)} (${wholePercent(part, calls)}%)` : formatCount(part);
}

/** The figures of the review window, in the order the opened row shows them. */
export function windowFacts(score: PointScore): WindowFact[] {
	const { counts } = score;
	const facts: WindowFact[] = [
		{
			label: 'Applied',
			value: share(counts.applied_on, counts.calls),
			tip: 'Calls whose answer changed what mike did.'
		},
		{
			label: 'Failed',
			value: share(counts.fail_open, counts.calls),
			tip: 'Calls without a usable answer. A point that a session waits for then acts as with decisions off; background work tries again later.'
		}
	];
	if (counts.refused > 0)
		facts.push({
			label: 'Not sent',
			value: formatCount(counts.refused),
			tip: 'Calls the model did not take because it was busy with others. Before 26 December 2026 also calls stopped by a limit or a missing key.'
		});
	if (counts.schema_errors > 0)
		facts.push({ label: 'Unreadable answers', value: formatCount(counts.schema_errors) });
	if (counts.question_refusals > 0)
		facts.push({ label: 'Questions Jev declined', value: formatCount(counts.question_refusals) });
	facts.push({ label: '95% answered within', value: formatMs(counts.latency_p95_ms) });
	if (score.auroc !== null)
		facts.push({
			label: 'AUROC',
			value: score.auroc.toFixed(2),
			tip: 'How often a right answer scored higher than a wrong one. 0.50 is chance.'
		});
	if (counts.cost_usd > 0) facts.push({ label: 'Spend', value: formatSpend(counts.cost_usd) });
	if (score.labels_short > 0)
		facts.push({
			label: 'Labels needed',
			value: `${formatCount(score.labels_short)} more`,
			tip: 'The review needs 30 labels.'
		});
	return facts;
}

export function hasHistory(rows: readonly DecisionPointRow[]): boolean {
	return rows.some((row) => (row.weekly?.length ?? 0) > 0);
}
