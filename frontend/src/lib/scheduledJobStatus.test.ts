import { describe, expect, it } from 'vitest';
import { lastRunFailed, textReportsFailure } from './scheduledJobStatus';

const PROMOTION_ALARM =
	'The latest run, finished 2026-12-22 03:30 UTC, raised an alarm (exit code 3) and still wrote its report. Alarm output: edited by hand: /home/op/mike/.claude/rules/mike-lessons.md';

describe('lastRunFailed', () => {
	it('is false for a job that ran and raised an alarm', () => {
		expect(lastRunFailed({ state: 'ok', last_exit_code: 3 })).toBe(false);
	});

	it('is true for a job the server calls failing, whatever its exit code', () => {
		expect(lastRunFailed({ state: 'failing', last_exit_code: 1 })).toBe(true);
		expect(lastRunFailed({ state: 'failing', last_exit_code: null })).toBe(true);
	});
});

describe('textReportsFailure', () => {
	it('is false for a run that raised an alarm, even when its alarm speaks of a failure', () => {
		expect(textReportsFailure(PROMOTION_ALARM)).toBe(false);
		expect(textReportsFailure(`${PROMOTION_ALARM}; eval: judge_failed open`)).toBe(false);
	});

	it('is true for a failed run, even when its output speaks of an alarm', () => {
		expect(
			textReportsFailure(
				'1 run(s) in a row failed. The latest, finished 2026-12-04 03:30 UTC, exited with code 1. Last output lines: raised an alarm'
			)
		).toBe(true);
	});
});
