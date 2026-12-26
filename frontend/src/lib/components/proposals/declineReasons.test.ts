import { describe, expect, it } from 'vitest';
import { DECLINE_REASONS, declinedOutcome } from './declineReasons';

describe('decline reasons', () => {
	it('offers the four reasons the API takes, in one order', () => {
		expect(DECLINE_REASONS.map((r) => r.value)).toEqual([
			'duplicate',
			'wrong_home',
			'wording',
			'not_useful'
		]);
	});

	it('says the reason in the outcome when it is known', () => {
		expect(declinedOutcome('wrong_home')).toBe(
			'Declined because it is not for this file. It stays a lesson and is not added to any file.'
		);
		expect(declinedOutcome(null)).toBe('Declined. It stays a lesson and is not added to any file.');
	});
});
