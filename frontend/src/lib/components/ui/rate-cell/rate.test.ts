import { describe, expect, it } from 'vitest';
import { rateTier, wholePercent } from './rate';

describe('wholePercent', () => {
	it('keeps 100 and 0 for all and none', () => {
		expect(wholePercent(330, 331)).toBe(99);
		expect(wholePercent(1, 400)).toBe(1);
		expect(wholePercent(50, 50)).toBe(100);
		expect(wholePercent(0, 12)).toBe(0);
		expect(wholePercent(0, 0)).toBe(0);
		expect(wholePercent(11, 16)).toBe(69);
	});
});

describe('rateTier', () => {
	it('changes at 1, 10 and 30 labels', () => {
		expect([0, 1, 9, 10, 29, 30].map(rateTier)).toEqual([
			'none',
			'few',
			'few',
			'some',
			'some',
			'enough'
		]);
	});
});
