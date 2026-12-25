/** The least number of labels the review needs before it judges a point (`MIN_LABELS`). */
export const ENOUGH_LABELS = 30;
/** Under this many, one label moves the rate by more than ten points. */
export const FEW_LABELS = 10;

export type RateTier = 'enough' | 'some' | 'few' | 'none';

export function rateTier(total: number): RateTier {
	if (total <= 0) return 'none';
	if (total < FEW_LABELS) return 'few';
	return total < ENOUGH_LABELS ? 'some' : 'enough';
}

/** A whole percentage that reads 100 only when every one counts, and 0 only when none does. */
export function wholePercent(part: number, total: number): number {
	if (total <= 0 || part <= 0) return 0;
	if (part >= total) return 100;
	return Math.min(99, Math.max(1, Math.round((100 * part) / total)));
}
