import { describe, expect, it } from 'vitest';
import { localiseUtc } from './capabilityTime';

const NOW = Date.parse('2026-12-04T20:30:00Z');

describe('localiseUtc', () => {
	it('writes a UTC stamp on the South African clock, without the day when it is today', () => {
		expect(localiseUtc('succeeded for Steerers (2026-12-04 19:47 UTC)', NOW)).toBe(
			'succeeded for Steerers (21:47 SAST)'
		);
	});

	it('keeps the day for another day and rolls it over midnight', () => {
		expect(localiseUtc('finished 2026-12-04 03:30 UTC', NOW)).toBe('finished 05:30 SAST');
		expect(localiseUtc('next 2026-12-05 23:30 UTC', NOW)).toBe('next 01:30 SAST, 6 Dec');
	});

	it('reads seconds and a +00 offset', () => {
		expect(localiseUtc('Last pass at 2026-12-04 20:21:46.973288725 UTC: rebuilt', NOW)).toBe(
			'Last pass at 22:21 SAST: rebuilt'
		);
		expect(localiseUtc('open since 2026-11-29 10:47:45.917084+00 -', NOW)).toBe(
			'open since 12:47 SAST, 29 Nov -'
		);
	});

	it('leaves text without a stamp alone', () => {
		expect(localiseUtc('no time here', NOW)).toBe('no time here');
	});
});
