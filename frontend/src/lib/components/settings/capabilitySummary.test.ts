import { describe, expect, it } from 'vitest';
import { ACTOR_WORK, actorWork } from '$lib/test-support/actorWorkFixtures';
import { openDetail, summarizeCapability } from './capabilitySummary';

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

describe('summarizeCapability', () => {
	it('groups the thousands of a count the server sends as text', () => {
		expect(summarizeCapability('project_knowledge', '1000+ sources embedded, 12 pending')).toBe(
			'1,000+ embedded · 12 pending · 0 failed'
		);
	});

	it('counts the actors and those that need attention', () => {
		const healthy = [actorWork('turn_judge'), actorWork('reply_label')];
		const held = actorWork('fleet_steerer', { problems: ['held_too_long', 'repeats_calls'] });
		const failing = actorWork('judge_effect', { problems: ['keeps_failing'] });
		const line = (work: typeof healthy) => summarizeCapability('scoped_work', 'server text', work);
		expect(line(ACTOR_WORK)).toBe('11 actors · 1 needs attention');
		expect(line([...healthy, held, failing])).toBe('4 actors · 2 need attention');
		expect(line(healthy)).toBe('2 actors · none needs attention');
	});

	it('leaves the server sentence standing while the work is not known', () => {
		expect(
			summarizeCapability(
				'scoped_work',
				'The work of each actor is not known; last read at 2026-12-17 02:10:00 UTC'
			)
		).toBeNull();
	});

	it('starts the worker ownership line with the role status when it is not known', () => {
		const line = (held: string) =>
			summarizeCapability(
				'llm_worker_lease',
				`Machine abcd holds ${held}. Another machine holds no role. Role status is not known; last read at 2026-12-17 02:10:00 UTC.`
			);
		expect(line('judge_worker')).toBe('role status not known · 1 here · 0 on other machines');
		expect(line('no role')).toBe('role status not known');
	});

	it('says how many jobs this machine may not run', () => {
		expect(
			summarizeCapability(
				'scheduled_jobs',
				'Learning promotion: This machine may not run this job now: machine fenced.'
			)
		).toBe('1 not admitted');
	});

	it('counts a run that raised an alarm apart from a failing one', () => {
		expect(
			summarizeCapability(
				'scheduled_jobs',
				'Learning promotion: The latest run, finished 2026-12-22 03:30 UTC, raised an alarm (exit code 3) and still wrote its report. Alarm output: edited by hand: /home/op/mike/.claude/rules/mike-lessons.md | Weekly usage audit: 1 run(s) in a row failed. The latest, finished 2026-12-20 06:04 UTC, exited with code 2.'
			)
		).toBe('1 failing · 1 raised an alarm');
	});
});
