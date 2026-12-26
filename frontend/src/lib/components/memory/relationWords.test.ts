import { describe, expect, it } from 'vitest';
import {
	confirmedResult,
	decidedBefore,
	otherKinds,
	rejectLabel,
	rejectedResult,
	relationClaim
} from './relationWords';

const pair = { from_lesson_id: 412, to_lesson_id: 398 };

describe('relation words', () => {
	it.each([
		['supersedes', 'Lesson 412 replaces lesson 398'],
		['refines', 'Lesson 412 adds to lesson 398'],
		['recurs', 'Lesson 412 says the same as lesson 398'],
		['contradicts', 'Lesson 412 says the opposite of lesson 398']
	] as const)('says what %s claims', (kind, claim) => {
		expect(relationClaim({ ...pair, kind })).toBe(claim);
	});

	it('offers every other kind in one order, never the rejected one', () => {
		expect(rejectLabel({ ...pair, kind: 'refines' })).toBe('Reject, because lesson 412');
		expect(otherKinds('refines').map((c) => c.text)).toEqual([
			'replaces it',
			'says the same again',
			'says the opposite',
			'is unrelated'
		]);
		expect(otherKinds('supersedes').map((c) => c.value)).toEqual([
			'refines',
			'recurs',
			'contradicts',
			'unrelated'
		]);
	});

	it('says that only a confirmed replacement changes what sessions get', () => {
		expect(confirmedResult({ ...pair, kind: 'supersedes' })).toBe(
			'Confirmed. Sessions no longer get lesson 398.'
		);
		expect(confirmedResult({ ...pair, kind: 'recurs' })).toBe('Confirmed. Nothing else changes.');
	});

	it('says when the relation had been decided the other way', () => {
		const replaces = { ...pair, kind: 'supersedes' } as const;
		expect(decidedBefore({ ...replaces, status: 'rejected' })).toBe(
			'It had already been rejected.'
		);
		expect(decidedBefore({ ...replaces, status: 'confirmed' })).toBe(
			'It had already been confirmed. Sessions no longer get lesson 398.'
		);
		expect(decidedBefore({ ...pair, kind: 'recurs', status: 'confirmed' })).toBe(
			'It had already been confirmed.'
		);
	});

	it('repeats the reason of a rejection, and that no relation comes of it', () => {
		expect(rejectedResult({ ...pair, kind: 'refines' })).toBe('Rejected.');
		expect(rejectedResult({ ...pair, kind: 'refines' }, 'recurs')).toBe(
			'Rejected, because lesson 412 says the same as lesson 398. No new relation is made.'
		);
		expect(rejectedResult({ ...pair, kind: 'refines' }, 'unrelated')).toBe(
			'Rejected, because lesson 412 is unrelated to lesson 398. No new relation is made.'
		);
	});
});
