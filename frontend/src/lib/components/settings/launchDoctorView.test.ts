import { describe, expect, it } from 'vitest';
import { viewDoctor } from './launchDoctorView';
import type { DoctorReport } from '$lib/api/launches';

const check = (name: string, passed: boolean, detail: string, remedy: string | null = null) => ({
	name,
	passed,
	detail,
	remedy
});

describe('viewDoctor', () => {
	const report: DoctorReport = {
		backend: 'herdr',
		passed: false,
		checks: [
			check('probe: hc on PATH', true, 'hc 0.1.23 at hc'),
			check('validate: hc on PATH', true, 'hc 0.1.23 at hc'),
			check('validate: claude starts in herdr-core', true, 'herdr-core ran `claude --version`: '),
			check('inspect api', false, 'did not answer', 'start the proxy'),
			check('last validation', true, '848s ago by doctor (passed)')
		]
	};

	it('merges a probe and its validate row into one', () => {
		const view = viewDoctor(report);
		expect(view.passed.map((c) => c.name)).toEqual(['hc on PATH', 'claude starts in herdr-core']);
	});

	it('lists the failing check first with its fix and drops a stale green last validation', () => {
		const view = viewDoctor(report);
		expect(view.failed.map((c) => [c.name, c.remedy])).toEqual([
			['inspect api', 'start the proxy']
		]);
		expect([...view.failed, ...view.passed].some((c) => c.name === 'last validation')).toBe(false);
	});

	it('says a command with nothing after its colon printed no output', () => {
		const view = viewDoctor(report);
		expect(view.passed[1]!.detail).toBe('herdr-core ran `claude --version` and printed no output');
	});

	it('keeps last validation when the run passed', () => {
		const view = viewDoctor({ ...report, passed: true, checks: [report.checks[4]!] });
		expect(view.passed.map((c) => c.name)).toEqual(['last validation']);
	});
});
