import { describe, expect, it } from 'vitest';
import { leaseJobName, REMOVED_LEASE_JOBS } from './leaseJobNames';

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
