import { describe, expect, it } from 'vitest';
import { alarmLines, lastRunFailed, raisedAlarm, textReportsFailure } from './scheduledJobStatus';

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

describe('raisedAlarm', () => {
	it('is true only for a run that did its work and exited with a code of its own', () => {
		expect(raisedAlarm({ state: 'ok', last_exit_code: 3 })).toBe(true);
		expect(raisedAlarm({ state: 'ok', last_exit_code: 0 })).toBe(false);
		expect(raisedAlarm({ state: 'ok', last_exit_code: null })).toBe(false);
		expect(raisedAlarm({ state: 'failing', last_exit_code: 3 })).toBe(false);
	});
});

describe('alarmLines', () => {
	const about = (...lines: string[]) =>
		alarmLines(
			`The latest run, finished 2026-12-20 06:04 UTC, raised an alarm (exit code 1) and still wrote its report. Alarm output: ${lines.join('; ')}`
		).map((line) => [line.about?.label, line.about?.href]);

	it("keeps the alarm's own words and links them to what they are about", () => {
		expect(alarmLines(PROMOTION_ALARM)).toEqual([
			{
				text: 'edited by hand: /home/op/mike/.claude/rules/mike-lessons.md',
				about: { label: 'mike-lessons.md', href: '/projects/%2Fhome%2Fop%2Fmike' }
			}
		]);
		expect(
			about(
				'edited by hand: /home/op/.claude/skills/shared-workflows/SKILL.md',
				'Could not write /home/op/mike/.claude/rules/mike-lessons.md: Permission denied (os error 13)',
				'filter rule "Shortens the tool list" has not applied since 10 Nov',
				'cache re-write rate 3.1% exceeds 1.5% — check mike#252 has not regressed',
				'mean context 210k exceeds 180k per request — sessions are running too long',
				"3 alarms about mike's own judges are open, the oldest since 2 Nov 2026 — see /settings/workers",
				'eval: no metrics rollup for 36h — the eval_metrics worker is not running'
			)
		).toEqual([
			['shared-workflows', '/skills'],
			['mike-lessons.md', '/projects/%2Fhome%2Fop%2Fmike'],
			['filter rules', '/filter/workbench'],
			['prompt cache', '/diagnostics/prompt-cache'],
			['sessions', '/sessions'],
			['workers', '/settings/workers'],
			['workers', '/settings/workers']
		]);
	});

	it('links a file mike replaced to its project or to skills, not to the copy of its old text', () => {
		const copy = '(old text: /home/op/.local/state/mike-learning-promotion/retired/ab-cd.md)';
		expect(
			about(
				`changed since mike wrote it, written again: /home/op/mike/.claude/rules/mike-lessons.md ${copy}`,
				`changed since mike wrote it, removed: /home/op/radar/.claude/skills/releases/SKILL.md ${copy}`,
				`not recorded by mike, written again: /home/op/mike/.claude/worktrees/a/.claude/rules/mike-lessons.md ${copy}`
			)
		).toEqual([
			['mike-lessons.md', '/projects/%2Fhome%2Fop%2Fmike'],
			['releases', '/skills'],
			['mike-lessons.md', '/projects/%2Fhome%2Fop%2Fmike%2F.claude%2Fworktrees%2Fa']
		]);
	});

	it('leaves out the path of the full report and keeps an alarm no page is about', () => {
		expect(about('something new', 'full report: /home/op/2026-12-20.txt')).toEqual([
			[undefined, undefined]
		]);
	});

	it('finds none in any other text', () => {
		expect(alarmLines('')).toEqual([]);
		expect(alarmLines('1 run(s) in a row failed. Last output lines: a; b')).toEqual([]);
		expect(
			alarmLines(
				'The latest run, finished 2026-12-20 06:04 UTC, raised an alarm (exit code 1) and still wrote its report. The script printed nothing.'
			)
		).toEqual([]);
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
