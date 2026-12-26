import { describe, expect, it } from 'vitest';
import { arrange, SIDE_BY_SIDE, type Arrangement, type PartHeights } from './arrange';

const SHORT = { use: 184, leftOut: 81, evidence: 81 };
const of = (facts: number, answers: number, change: Partial<PartHeights> = {}): PartHeights => ({
	facts: Math.min(facts, 701),
	allFacts: facts,
	answers,
	...SHORT,
	...change
});
function holeOf(heights: PartHeights, { left, right }: Arrangement): number {
	const total = (parts: Arrangement['left']) => parts.reduce((sum, p) => sum + heights[p], 0);
	return Math.abs(total(left) - total(right));
}

describe('arrange', () => {
	it('leaves no empty column when the facts are held back', () => {
		const placed = arrange(of(0, 255), false);
		expect([...placed.left, ...placed.right, ...placed.wide].sort()).toEqual(
			['answers', 'evidence', 'leftOut', 'use'].sort()
		);
		expect(placed.left.length * placed.right.length).toBeGreaterThan(0);
	});

	it('lets facts that scroll take the height of the column beside them', () => {
		expect(arrange(of(1_400, 255))).toEqual({ ...SIDE_BY_SIDE, filled: true });
	});

	it('gives a long list of answers the full width, and the facts too when little is left', () => {
		const heights = of(701, 3_131);
		const placed = arrange(heights);
		expect(placed.wide).toEqual(['facts', 'answers']);
		expect(holeOf(heights, placed)).toBeLessThan(40);
		expect(arrange(of(300, 3_131)).wide).toEqual(['answers']);
	});

	it.each([
		of(515, 166),
		of(60, 120),
		of(90, 420),
		of(5_000, 80, { use: 60 }),
		of(400, 700),
		of(701, 1_500, { evidence: 900 }),
		of(200, 255, { evidence: 400 })
	])('keeps every part once and leaves no large hole: $facts, $answers', (heights) => {
		const placed = arrange(heights);
		const parts = [...placed.left, ...placed.right, ...placed.wide];
		expect(parts.sort()).toEqual(['answers', 'evidence', 'facts', 'leftOut', 'use']);
		if (!placed.filled) expect(holeOf(heights, placed)).toBeLessThan(160);
	});

	it('stands the parts side by side where nothing can be measured', () => {
		expect(arrange(of(0, 0, { use: 0, leftOut: 0, evidence: 0 }))).toEqual(SIDE_BY_SIDE);
	});
});
