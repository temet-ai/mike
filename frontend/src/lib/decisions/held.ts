import type { HeldComparison } from '$lib/api/decisions';

/** The measures shown, in this order. The others are for reading in the export. */
const MEASURES = ['did_it', 'broke_it', 'did_it_later'];

/** Sessions each side has to have before a difference says anything. */
export const FEWEST_SESSIONS = 30;

/** The comparisons scope by scope: all draws first, then the parts of them as sent. */
export function heldGroups(
	comparisons: readonly HeldComparison[]
): { scope: string; rows: HeldComparison[] }[] {
	const scopes = [...new Set(comparisons.map((one) => one.scope ?? ''))].sort(
		(a, b) => Number(b === 'all') - Number(a === 'all')
	);
	return scopes
		.map((scope) => ({
			scope,
			rows: MEASURES.flatMap(
				(measure) =>
					comparisons.find((one) => (one.scope ?? '') === scope && one.measure === measure) ?? []
			)
		}))
		.filter((group) => group.rows.length > 0);
}

/** The sessions on the smaller side, which is the side that has to reach the least number. */
export function sessionsSoFar({ sent, kept_back }: HeldComparison): number {
	return Math.min(sent?.sessions ?? 0, kept_back?.sessions ?? 0);
}

/** A comparison without a known finding is treated as one with too few sessions: no difference is claimed. */
export function isTooFew({ finding }: HeldComparison): boolean {
	return finding === undefined || finding === null || finding === 'too_few_sessions';
}
