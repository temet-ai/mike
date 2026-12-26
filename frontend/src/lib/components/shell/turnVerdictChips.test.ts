import { describe, expect, it } from 'vitest';
import { verdictSource, sourceTip, reactionTip } from './turnVerdictChips';
import { turnVerdictsPath } from '$lib/api/turnVerdicts';

describe('verdictSource', () => {
	it('names the projection source', () => {
		expect(verdictSource({ outcome: 'corrected', outcome_source: 'judge' })).toBe('judge');
		expect(verdictSource({ outcome: 'accepted', outcome_source: 'operator' })).toBe('operator');
		expect(verdictSource({ outcome: 'accepted', outcome_source: 'review' })).toBe(
			'unverified review'
		);
		expect(verdictSource({ outcome: 'unknown', outcome_source: 'no_verdict' })).toBe('no verdict');
		expect(verdictSource({ outcome: 'abandoned', outcome_source: 'frustration_close' })).toBe(
			'frustration close'
		);
	});

	it('tells a legacy label from a turn still waiting', () => {
		expect(verdictSource({ outcome: 'abandoned', outcome_source: null, legacy: true })).toBe(
			'legacy'
		);
		expect(verdictSource({ outcome: 'unknown', outcome_source: null, pending: true })).toBe(
			'pending'
		);
		expect(verdictSource({ outcome: 'shipped' })).toBe('legacy');
		expect(verdictSource({ outcome: 'unknown' })).toBe('pending');
	});

	it('has a tip for every source and falls back to the code for an unknown axis value', () => {
		expect(sourceTip('unverified review')).toContain('Nobody knows who chose it');
		expect(sourceTip('operator')).toContain('blind check');
		expect(reactionTip('corrected')).toContain('wrong');
		expect(reactionTip('future')).toBe('future');
		expect(turnVerdictsPath(42)).toBe('/api/operator-turns/42/verdicts');
	});
});
