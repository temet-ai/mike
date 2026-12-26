import { describe, expect, it } from 'vitest';
import {
	formatDay,
	formatInstant,
	formatMs,
	formatPoints,
	formatProbability,
	localTimes,
	questionText,
	windowLabel,
	windowOf
} from './format';

describe('figures', () => {
	it('formats times', () => {
		expect([null, undefined, 0.4, 774.5, 1865].map(formatMs)).toEqual([
			'—',
			'—',
			'<1 ms',
			'775 ms',
			'1,865 ms'
		]);
	});

	it('writes a chance as 0% or 100% only when it is exactly that', () => {
		expect([0, 0.002, 0.35, 0.996, 1].map(formatProbability)).toEqual([
			'0%',
			'<1%',
			'35%',
			'>99%',
			'100%'
		]);
	});

	it('gives a difference in points with its sign', () => {
		expect([0.02, -0.05, 0, 0.064].map(formatPoints)).toEqual(['+2', '-5', '0', '+6.4']);
	});
});

describe('days and windows', () => {
	it('writes the ISO times in a text as local time and leaves the rest of it', () => {
		const [first, second] = ['2026-12-26T18:58:40.246601+00:00', '2026-12-26T19:14:22Z'];
		expect(localTimes(`Queued at ${first}. Then at ${second}, in room 2026-12.`)).toBe(
			`Queued at ${formatInstant(first)}. Then at ${formatInstant(second)}, in room 2026-12.`
		);
		// Without a zone there is no telling which moment it was.
		expect(localTimes('m3, 2026-12-26T18:58')).toBe('m3, 2026-12-26T18:58');
	});

	it('writes a question that is stored in parts as sentences, the main part first', () => {
		const at = '2026-12-26T19:14:22Z';
		expect(questionText({ note: 'Not at once', compare: ['a', 'b c'], question: 'Is it?' })).toBe(
			'Is it? Note: Not at once. Compare: “a”, “b c”.'
		);
		expect(questionText({ what: 'It broke', examples: ['no', 'why?'] })).toBe(
			'It broke. Examples: “no”, “why?”.'
		);
		expect(questionText({ what: `Since ${at}` })).toBe(`Since ${formatInstant(at)}.`);
		expect(questionText({ known_since: 2 })).toBe('Known since: 2.');
		expect(['Plain.', null, undefined].map(questionText)).toEqual(['Plain.', '', '']);
	});

	it('names the year only when it is another one', () => {
		const now = Date.parse('2026-12-26T12:00:00Z');
		expect(formatDay('2026-11-15T10:00:00Z', now)).toBe('15 Nov');
		expect(formatDay('2025-11-15T10:00:00Z', now)).toBe('15 Nov 2025');
		expect(formatDay(null, now)).toBe('—');
	});

	it('falls back to seven days for a window it does not offer', () => {
		expect([null, '1', '28', '5'].map(windowOf)).toEqual([7, 1, 28, 7]);
		expect(windowLabel(1)).toBe('24 hours');
	});
});
