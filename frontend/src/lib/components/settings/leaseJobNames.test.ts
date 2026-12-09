import { describe, expect, it } from 'vitest';
import { leaseJobName, REMOVED_LEASE_JOBS } from './leaseJobNames';
import { ratesSentence } from './guardCalibration';

describe('leaseJobName', () => {
	it('uses the scheduled-jobs name, then a fixed name, then the key in sentence case', () => {
		const scheduled = new Map([['decisions_loop', 'Decisions loop']]);
		expect(leaseJobName('decisions_loop', scheduled)).toBe('Decisions loop');
		expect(leaseJobName('wright_engineer', scheduled)).toBe('Wright engineer');
		expect(leaseJobName('work_registry', scheduled)).toBe('Work registry');
	});
	it('leaves out the removed compressor', () => {
		expect(REMOVED_LEASE_JOBS.has('compressor_loop')).toBe(true);
	});
});

describe('ratesSentence', () => {
	it('says the scope once', () => {
		expect(
			ratesSentence([
				'the operator corrected 159 of 406 replied turns in all projects',
				'17 of 128 session ends in all projects closed in frustration'
			])
		).toBe(
			'You corrected 159 of 406 replied turns · 17 of 128 sessions ended in frustration, all projects'
		);
	});
	it('keeps text it does not recognise', () => {
		expect(ratesSentence(['something else'])).toBe('something else');
	});
});
