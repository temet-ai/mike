import { describe, expect, it } from 'vitest';
import type { ScheduledJob } from '$lib/api/scheduledJobs';
import {
	HAND_EDITED,
	NOW_DAY,
	TIME_ZONE,
	iso,
	realJob,
	realJobs
} from '../__fixtures__/scheduledJobs';
import {
	axisPercent,
	describeLane,
	hoverSegments,
	offsetMinutes,
	runStrip,
	sastText,
	spanSegments,
	windowShape
} from './jobClock';
import {
	fixText,
	groupJobs,
	jobStatus,
	namedCauseFix,
	relativeTime,
	rowView,
	runsOnAnotherMachine
} from './scheduledJobs';

const NOW = NOW_DAY;
const at = (offsetMs: number): string => iso(NOW + offsetMs);
const ctx = { queued: false, machineUuid: null, now: NOW, timeZone: TIME_ZONE };

function job(overrides: Partial<ScheduledJob> = {}): ScheduledJob {
	return realJob('cargo_sweep', overrides);
}

describe('relativeTime', () => {
	it('words past and future times', () => {
		expect(relativeTime(at(-5 * 60_000), NOW)).toBe('5m ago');
		expect(relativeTime(at(6 * 3_600_000), NOW)).toBe('in 6h');
		expect(relativeTime(at(500), NOW)).toBe('just now');
		expect(relativeTime(null, NOW)).toBe('—');
	});
});

describe('jobStatus', () => {
	it('takes the first match in the precedence order', () => {
		expect(jobStatus(job({ state: 'unavailable' }), ctx)).toBe('unavailable');
		const remote = job({ scope: 'one_machine', owner_machine_uuid: 'mac' });
		expect(jobStatus(remote, { ...ctx, machineUuid: 'omit' })).toBe('elsewhere');
		expect(jobStatus(job({ running_since: at(-1_000), enabled: false }), ctx)).toBe('running');
		expect(jobStatus(job({ run_requested_at: at(-1_000) }), ctx)).toBe('queued');
		expect(jobStatus(job(), { ...ctx, queued: true })).toBe('queued');
		expect(jobStatus(job({ enabled: false, state: 'failing' }), ctx)).toBe('off');
		expect(jobStatus(job({ state: 'failing' }), ctx)).toBe('failing');
		expect(
			jobStatus(
				job({ state: 'overdue', last_started_at: at(-86_400_000), next_run_at: at(-3_600_000) }),
				ctx
			)
		).toBe('overdue');
		expect(jobStatus(job({ state: 'never_run', last_started_at: null }), ctx)).toBe('never_run');
		expect(jobStatus(job(), ctx)).toBe('ok');
	});

	it('never calls a job overdue when it started a run after the missed time', () => {
		const ranSince = job({
			state: 'overdue',
			last_trigger: 'manual',
			last_started_at: at(-60_000),
			next_run_at: at(-3_600_000)
		});
		const view = rowView(ranSince, ctx);
		expect(view.status).toBe('ok');
		expect(view.lastRan).toBe('ran 1m ago · started by hand');
	});

	it('tells another machine apart from this one', () => {
		const j = job({ scope: 'one_machine', owner_machine_uuid: 'mac' });
		expect(runsOnAnotherMachine(j, 'omit')).toBe(true);
		expect(runsOnAnotherMachine(j, 'mac')).toBe(false);
		expect(runsOnAnotherMachine(j, null)).toBe(false);
	});
});

describe('rowView', () => {
	it("shows a leased job's role status and an unleased job's worker status, reason in plain words", () => {
		const leased = rowView(job({ role_status: 'holder_down' }), ctx).worker;
		expect(leased?.word).toBe('machine down');
		expect(leased?.tone).toBe('danger');
		// A healthy worker shows no mark; its words join the job mark's tooltip.
		const quiet = rowView(job({ role_status: 'quiet_on_schedule' }), ctx);
		expect(quiet.worker).toBeNull();
		expect(quiet.statusTip).toBe(
			'The last run succeeded and none is late. Its worker is up and waits for its next window.'
		);
		expect(rowView(job({ role_status: 'running' }), ctx).worker).toBeNull();
		expect(rowView(job({ role_status: null, worker_status: 'idle' }), ctx).worker).toBeNull();
		expect(rowView(job({ role_status: 'held_by_nobody' }), ctx).worker?.word).toBe(
			'nobody holds it'
		);
		expect(rowView(job({ role_status: 'build_predates_state' }), ctx).worker?.word).toBe(
			'older build'
		);
		const declined = rowView(
			job({ role_status: null, worker_status: 'declined', worker_status_reason: 'no_checkout' }),
			ctx
		).worker;
		expect(declined?.word).toBe('not started: no checkout');
		expect(declined?.tone).toBe('info');
		const off = rowView(
			job({ role_status: null, worker_status: 'off', worker_status_reason: 'disabled_setting' }),
			ctx
		).worker;
		expect(off?.word).toBe('worker off');
		expect(off?.tip).toContain('turned off in settings');
		// Under a job that is itself off, an off worker adds nothing.
		expect(
			rowView(job({ enabled: false, state: 'off', role_status: 'off' }), ctx).worker
		).toBeNull();
		expect(rowView(job({ role_status: null, worker_status: null }), ctx).worker).toBeNull();
	});

	it('reads a run that raised an alarm as an alarm to look at, never as failing', () => {
		const view = rowView(job({ state: 'ok', last_exit_code: 3 }), ctx);
		expect(view.status).toBe('alarm');
		expect(view.attention).toBe(true);
		expect(view.runDisabled).toBe(false);
	});

	it("shows an alarm's own text and does not offer another run as its answer", () => {
		const view = rowView(realJob('learning_promote', HAND_EDITED), ctx);
		expect(view.word).toBe('raised an alarm');
		expect(view.statusTip).toContain('edited by hand: /home/op/mike/.claude/rules/mike-lessons.md');
		expect(view.alarms.map((alarm) => alarm.about?.label)).toEqual(['mike-lessons.md']);
		expect(view.runVariant).toBe('outline');
	});

	it('calls a job late, not alarmed, when its last run raised an alarm and the next never came', () => {
		const late = job({
			state: 'overdue',
			last_exit_code: 3,
			last_started_at: at(-86_400_000),
			next_run_at: at(-3_600_000)
		});
		expect(rowView(late, ctx).word).toBe('late');
	});

	it('says each state in plain words', () => {
		const words = (overrides: Partial<ScheduledJob>) => rowView(job(overrides), ctx).word;
		expect(words({})).toBe('ran well');
		expect(words({ state: 'failing', last_exit_code: 2 })).toBe('failing');
		expect(words({ state: 'never_run', last_started_at: null })).toBe('never ran');
	});

	it('says how often in a row a job failed the same way, and since when', () => {
		const repeated = { times: 41, since: '2026-11-08T21:33:00Z' };
		const streak = (overrides: Partial<ScheduledJob>) =>
			rowView(job({ repeated, ...overrides }), ctx).streak;
		expect(streak({ state: 'failing' })).toBe('41 in a row since 8 Nov, 23:33');
		expect(streak({ last_exit_code: 3 })).toBe('41 in a row since 8 Nov, 23:33');
		expect(streak({ state: 'failing', repeated: null })).toBeNull();
		// A run under way shows its own start.
		expect(streak({ running_since: at(-1_000) })).toBeNull();
	});

	it('reads last ran and next on the South African clock', () => {
		const view = rowView(job(), ctx);
		expect(view.lastRan).toBe('ran 3h ago');
		expect(view.next).toBe('next 14:00 · in 2h');
	});

	it('reads a run stamped later than now as just now, never "ran in"', () => {
		const future = job({ last_started_at: at(2 * 3_600_000) });
		expect(rowView(future, ctx).lastRan).toBe('ran just now');
		const running = job({ running_since: at(5_000), last_started_at: at(5_000) });
		expect(rowView(running, ctx).lastRan).toBe('started just now');
	});

	it('names the weekday for a weekly job', () => {
		const audit = realJob('learning_audit');
		expect(rowView(audit, ctx).next).toBe('next Mon 03:00 · in 2d');
	});

	it('says never ran, due now and next after this run', () => {
		expect(rowView(job({ last_started_at: null }), ctx).lastRan).toBe('never ran');
		expect(rowView(job({ next_run_at: at(-60_000) }), ctx).next).toBe('due now');
		const running = job({
			running_since: at(-20_000),
			last_started_at: at(-20_000),
			next_run_at: at(-60_000)
		});
		const view = rowView(running, ctx);
		expect(view.lastRan).toBe('started 20s ago');
		expect(view.next).toBe('next after this run');
	});

	it('disables Run now exactly when the status blocks it', () => {
		const blocked = ['unavailable', 'elsewhere', 'running', 'queued', 'off'];
		const cases: [Partial<ScheduledJob>, string][] = [
			[{ state: 'unavailable' }, 'unavailable'],
			[{ scope: 'one_machine', owner_machine_uuid: 'mac' }, 'elsewhere'],
			[{ running_since: at(-1_000) }, 'running'],
			[{ run_requested_at: at(-1_000) }, 'queued'],
			[{ enabled: false, state: 'off' }, 'off'],
			[{ state: 'failing' }, 'failing'],
			[{}, 'ok']
		];
		for (const [overrides, status] of cases) {
			const view = rowView(job(overrides), { ...ctx, machineUuid: 'omit' });
			expect(view.status).toBe(status);
			expect(view.runDisabled).toBe(blocked.includes(status));
		}
	});

	it('names the machine that owns a job run elsewhere', () => {
		const owned = job({
			scope: 'one_machine',
			owner_machine_uuid: '3c997988-11ae-42ce-a56f-7338323be562',
			owner_machine_name: 'infra'
		});
		const view = rowView(owned, { ...ctx, machineUuid: 'omit' });
		expect(view.word).toBe('infra');
		expect(view.statusTip).toBe(
			'infra runs this job; this one does not. The machine that holds the role is up and its worker reports in.'
		);
		expect(view.runTip).toBe("infra runs this job. Run it from infra's mike.");
	});

	it('makes Run now the resolving action on an attention row', () => {
		expect(rowView(job({ state: 'failing' }), ctx).runVariant).toBe('default');
		expect(rowView(job(), ctx).runVariant).toBe('outline');
	});
});

describe('groupJobs', () => {
	it('orders groups and sorts each by where its window starts', () => {
		const groups = groupJobs(realJobs());
		expect(groups.map((g) => g.label)).toEqual([
			'Learning and memory',
			'Measurement',
			'Builds and tests'
		]);
		expect(groups.map((g) => g.jobs.map((j) => j.id))).toEqual([
			[
				'learning_promote',
				'lesson_relations',
				'learning_audit',
				'lessons_commit',
				'kit_reviews',
				'memory_review'
			],
			['usage_audit'],
			['cargo_sweep', 'nightly_tests']
		]);
	});

	it('puts a job with no or an unknown group last under Other, without mutating the input', () => {
		const input = [job({ id: 'z', group: null }), realJob('nightly_tests')];
		const groups = groupJobs(input);
		expect(groups.map((g) => g.label)).toEqual(['Builds and tests', 'Other']);
		expect(input.map((j) => j.id)).toEqual(['z', 'nightly_tests']);
	});
});

describe('jobClock', () => {
	it('puts 00:00 UTC in the middle of the axis', () => {
		expect(axisPercent(0)).toBe(50);
		expect(axisPercent(12 * 60)).toBe(0);
		expect(axisPercent(9 * 60 + 30)).toBeCloseTo(89.58, 1);
	});

	it('splits a span at the 12:00 UTC seam', () => {
		expect(spanSegments(11 * 60, 120)).toEqual([
			{ left: expect.closeTo(95.83, 1), width: expect.closeTo(4.17, 1) },
			{ left: 0, width: expect.closeTo(4.17, 1) }
		]);
	});

	it('draws a day window as one bar and an hourly one as ticks', () => {
		const relations = windowShape(realJob('lesson_relations').window);
		expect(relations).toMatchObject({ kind: 'bar', weekday: null });
		const audit = windowShape(realJob('learning_audit').window);
		expect(audit).toMatchObject({ kind: 'bar', weekday: 'Mon' });
		const sweep = windowShape(realJob('cargo_sweep').window);
		expect(sweep).toMatchObject({ kind: 'ticks' });
		expect(hoverSegments(realJob('cargo_sweep').window)).toHaveLength(4);
		expect(windowShape(null)).toEqual({ kind: 'none' });
	});

	it('finds the zone offset', () => {
		expect(offsetMinutes(NOW, TIME_ZONE)).toBe(120);
		expect(offsetMinutes(NOW, 'UTC')).toBe(0);
	});

	it('draws a run from the last 24 hours only', () => {
		expect(runStrip(job(), NOW)?.kind).toBe('complete');
		expect(runStrip(job({ state: 'failing', last_exit_code: 2 }), NOW)?.kind).toBe('error');
		expect(runStrip(job({ state: 'ok', last_exit_code: 3 }), NOW)?.kind).toBe('alarm');
		expect(runStrip(job({ last_started_at: at(-30 * 3_600_000) }), NOW)).toBeNull();
	});

	it('describes a lane in words', () => {
		expect(describeLane(realJob('lesson_relations'), NOW, TIME_ZONE)).toBe(
			'Starts once a day between 00:00 and 01:59 SAST. Last run 00:00–00:06 SAST, on schedule, exit 0.'
		);
		expect(describeLane(realJob('learning_audit'), NOW, TIME_ZONE)).toContain(
			'Starts once on Monday between 03:00 and 08:59 SAST.'
		);
		expect(describeLane(realJob('cargo_sweep'), NOW, TIME_ZONE)).toBe(
			'Starts at 02:00, 08:00, 14:00 and 20:00 SAST. Last run 08:00–08:02 SAST, on schedule, exit 0.'
		);
		expect(describeLane(realJob('learning_promote'), NOW, TIME_ZONE)).toContain(
			'Starts hourly at :30 from 22:30 to 05:30 SAST.'
		);
		expect(describeLane(job({ window: null }), NOW, TIME_ZONE)).toBe(
			'No schedule window reported.'
		);
	});
});

describe('sastText', () => {
	it('puts a quoted UTC time on the South African clock', () => {
		expect(sastText('finished 2026-12-04 03:30 UTC, next 2026-12-04 04:00:12 UTC')).toBe(
			'finished 05:30 SAST, 4 Dec, next 06:00 SAST, 4 Dec'
		);
	});
});

describe('namedCauseFix and fixText', () => {
	it('turns the server detail into one fix line', () => {
		const detail =
			"1 run(s) in a row failed. The latest did not run because this machine's mike binary and the database schema differ; redeploy this machine (database schema does not match this binary). No new attempt.";
		expect(namedCauseFix({ detail })).toBe(
			'Fix: redeploy this machine; its mike binary and the database schema differ'
		);
	});
	it('is null when the detail names no cause', () => {
		expect(namedCauseFix({ detail: 'The latest run raised an alarm (exit code 1).' })).toBeNull();
	});
	it('points the how-to at Output', () => {
		expect(fixText('Read the alarm lines in the detail, then run it.')).toBe(
			'Read the alarm lines in Output, then run it.'
		);
	});
});
