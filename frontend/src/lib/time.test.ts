import { describe, it, expect } from 'vitest';
import {
	formatUptime,
	formatClockLabel,
	formatClockAbsolute,
	formatCompactCount,
	formatSpan,
	formatDuration,
	formatTimeSpent,
	formatSastStamp
} from './time';

describe('formatUptime', () => {
	it('renders days and zero-padded hours', () => {
		const seconds = 4 * 86_400 + 2 * 3_600 + 30 * 60;
		expect(formatUptime(seconds)).toBe('4d 02h');
	});

	it('renders 0d for an uptime under one day', () => {
		expect(formatUptime(3_600)).toBe('0d 01h');
	});

	it('clamps negative input to zero', () => {
		expect(formatUptime(-500)).toBe('0d 00h');
	});
});

describe('formatClockLabel', () => {
	const NOW = new Date(2026, 6, 10, 15, 30, 0).getTime();

	it('renders same-day timestamps as HH:MM', () => {
		expect(formatClockLabel('2026-07-10T09:05:00', NOW)).toBe('09:05');
	});

	it('renders yesterday with its date', () => {
		expect(formatClockLabel('2026-07-09T21:00:00', NOW)).toBe('9 Jul · 21:00');
	});

	it('renders older timestamps as "Mon D · HH:MM"', () => {
		expect(formatClockLabel('2026-07-08T15:00:00', NOW)).toBe('8 Jul · 15:00');
	});

	it('renders "—" for unparseable input', () => {
		expect(formatClockLabel(null, NOW)).toBe('—');
		expect(formatClockLabel('not-a-date', NOW)).toBe('—');
	});
});

describe('formatClockAbsolute', () => {
	it('renders "Mon D, HH:MM"', () => {
		expect(formatClockAbsolute('2026-07-08T15:00:00')).toBe('8 Jul, 15:00');
	});

	it('renders empty string for unparseable input', () => {
		expect(formatClockAbsolute(null)).toBe('');
		expect(formatClockAbsolute('nope')).toBe('');
	});
});

describe('formatCompactCount', () => {
	it('renders thousands-separated below 100,000, matching formatCount', () => {
		expect(formatCompactCount(0)).toBe('0');
		expect(formatCompactCount(123)).toBe('123');
		expect(formatCompactCount(67_137)).toBe('67,137');
	});

	it('renders K for 100,000 up to 1,000,000', () => {
		expect(formatCompactCount(123_456)).toBe('123.5K');
	});

	it('renders M for millions', () => {
		expect(formatCompactCount(16_119_915)).toBe('16.1M');
		expect(formatCompactCount(45_197_760)).toBe('45.2M');
	});

	it('renders B for billions', () => {
		expect(formatCompactCount(11_233_045_073)).toBe('11.2B');
	});

	it('renders "—" for null/undefined', () => {
		expect(formatCompactCount(null)).toBe('—');
		expect(formatCompactCount(undefined)).toBe('—');
	});
});

describe('formatTimeSpent', () => {
	it('keeps one decimal under ten seconds only when it is not zero', () => {
		expect(formatTimeSpent(0)).toBe('0 s');
		expect(formatTimeSpent(0.4)).toBe('0.4 s');
		expect(formatTimeSpent(1)).toBe('1 s');
		expect(formatTimeSpent(9.3)).toBe('9.3 s');
	});

	it('uses whole seconds, then minutes, then hours and minutes', () => {
		expect(formatTimeSpent(9.97)).toBe('10 s');
		expect(formatTimeSpent(29)).toBe('29 s');
		expect(formatTimeSpent(345)).toBe('5 min 45 s');
		expect(formatTimeSpent(3_720)).toBe('1 h 2 min');
		expect(formatTimeSpent(5_220)).toBe('1 h 27 min');
		expect(formatTimeSpent(67_860)).toBe('18 h 51 min');
	});

	it('clamps negative and non-finite input to zero', () => {
		expect(formatTimeSpent(-5)).toBe('0 s');
		expect(formatTimeSpent(Number.NaN)).toBe('0 s');
	});
});

describe('formatDuration', () => {
	it('reads milliseconds in the same style', () => {
		expect(formatDuration(0)).toBe('0 s');
		expect(formatDuration(1_000)).toBe('1 s');
		expect(formatDuration(29_000)).toBe('29 s');
		expect(formatDuration(345_000)).toBe('5 min 45 s');
		expect(formatDuration(24_000_000)).toBe('6 h 40 min');
	});
});

describe('formatSastStamp', () => {
	it('shows an ISO instant on the South African clock with its zone named', () => {
		expect(formatSastStamp('2026-12-04T17:19:43.362242Z')).toBe('19:19 SAST, 4 Dec');
	});
	it('says Unknown for a missing instant', () => {
		expect(formatSastStamp(null)).toBe('Unknown');
	});
});

describe('formatSpan', () => {
	it('uses one style from seconds to hours', () => {
		expect(formatSpan(42)).toBe('42 s');
		expect(formatSpan(3_358)).toBe('55 min 58 s');
		expect(formatSpan(345)).toBe('5 min 45 s');
		expect(formatSpan(360)).toBe('6 min');
		expect(formatSpan(0)).toBe('0 s');
		expect(formatSpan(3_720)).toBe('1 h 2 min');
		expect(formatSpan(7_200)).toBe('2 h');
	});
});
