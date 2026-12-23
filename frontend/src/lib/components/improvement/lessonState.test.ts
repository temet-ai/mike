import { describe, expect, it } from 'vitest';
import {
	LESSON_DETAIL_ARCHIVED,
	LESSON_DETAIL_FROM_FINDS,
	LESSON_DETAIL_LIVE,
	LESSON_DETAIL_RAW,
	LESSON_DETAIL_REJECTED,
	LESSON_DETAIL_RETIRED
} from '$lib/test-support/improvementFixtures';
import { lessonState, stateLine, supplyLine } from './lessonState';

const RAW_TIME = /\d{4}-\d\d-\d\dT/;

describe('stateLine', () => {
	it.each([
		[LESSON_DETAIL_RAW, 'waiting', /^Read where it came from, then approve it/],
		[LESSON_DETAIL_LIVE, 'approved', /^You approved it on \d+ Sep.*, and sessions get it\./],
		[LESSON_DETAIL_FROM_FINDS, 'approved', /^The judge approved it by itself on \d+ Dec/],
		[
			LESSON_DETAIL_RETIRED,
			'retired',
			/A newer lesson replaced it on \d+ Nov.*, so no session gets it/
		],
		[LESSON_DETAIL_REJECTED, 'rejected', /^You rejected it on \d+ Sep.*, so no session gets it\.$/],
		[LESSON_DETAIL_ARCHIVED, 'archived', /because another lesson says the same, so no session/]
	] as const)('says what lesson %# is and what can be done in it', (lesson, state, line) => {
		expect(lessonState(lesson)).toBe(state);
		expect(stateLine(lesson)).toMatch(line);
		expect(stateLine(lesson)).not.toMatch(RAW_TIME);
	});

	it('asks for a decision only while the lesson waits', () => {
		const decided = [
			LESSON_DETAIL_LIVE,
			LESSON_DETAIL_RETIRED,
			LESSON_DETAIL_REJECTED,
			LESSON_DETAIL_ARCHIVED
		];
		for (const lesson of decided) expect(stateLine(lesson)).not.toMatch(/approve it|reject it/);
	});

	it('says why sessions no longer get a lesson that did not help', () => {
		const { retirement } = LESSON_DETAIL_RETIRED;
		expect(
			stateLine({ ...LESSON_DETAIL_RETIRED, retirement: { ...retirement!, kind: 'outcome' } })
		).toMatch(/Its judged uses spoke against it, so no session has got it since \d+ Nov/);
	});

	it('leaves out a day or a reason that was not recorded', () => {
		expect(
			stateLine({ ...LESSON_DETAIL_LIVE, id: 5, source: 'directive', approvedBy: null })
		).toMatch(/^It comes from a directive you approved, and sessions get it\./);
		expect(
			stateLine({ ...LESSON_DETAIL_ARCHIVED, archivedAt: null, archivedReason: 'unheard_of' })
		).toBe('It was archived, so no session gets it.');
	});
});

describe('supplyLine', () => {
	it('counts sessions and judged uses, and says from how many the effect is shown', () => {
		expect(supplyLine(LESSON_DETAIL_FROM_FINDS)).toMatch(
			/^Sent to 1 session since \d+ Dec( \d{4})?, \d\d:\d\d, with 0 judged uses\. Its effect on the project shows once 20 turns from the 14 days before and 20 from the 14 days after are judged; so far 36 and 2\.$/
		);
		expect(supplyLine({ ...LESSON_DETAIL_FROM_FINDS, effect: { status: 'not_computed' } })).toMatch(
			/; none counted yet\.$/
		);
	});

	it('stops at the counts once the effect is on the page or nothing more can come', () => {
		expect(supplyLine(LESSON_DETAIL_RETIRED)).toMatch(/, with 12 judged uses\.$/);
		expect(supplyLine(LESSON_DETAIL_LIVE)).toMatch(
			/^Sent to 14 sessions .*, with 9 judged uses\.$/
		);
	});
});
