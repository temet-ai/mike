import { describe, expect, it } from 'vitest';
import { openDetail } from './capabilitySummary';

describe('openDetail', () => {
	it('leaves the headline numbers out of the thread protocol row', () => {
		const detail =
			'Last hour: 525 main and subagent requests, 507 linked to the response they continue, 507 continues, 9 full re-sends. Last day: 89% linked.';
		expect(openDetail('thread_protocol', detail)).toBe('507 continues · 9 full re-sends');
	});
	it('names the problems first', () => {
		const detail =
			'1 tool-loop request(s) of one or two messages came without a thread, so their history is invisible. Last hour: 10 main and subagent requests, 8 linked to the response they continue, 475 continues, 8 full re-sends. Last day: 89% linked.';
		expect(openDetail('thread_protocol', detail)).toBe(
			'1 without a thread · 475 continues · 8 full re-sends'
		);
	});
	it('shows other rows whole', () => {
		expect(openDetail('persistence', 'Connected')).toBe('Connected');
	});
});
