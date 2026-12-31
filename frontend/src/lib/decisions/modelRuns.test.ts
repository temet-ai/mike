import { describe, expect, it } from 'vitest';
import { failedRunFixture, modelRunsFixture, smallRunFixture } from './__fixtures__/modelRuns';
import {
	changesOf,
	examplesOf,
	inUse,
	pointRuns,
	reasonOf,
	scoreGroups,
	secondsOf,
	totalsOf
} from './modelRuns';

const [newest] = modelRunsFixture();
if (!newest) throw new Error('no training');

describe('inUse', () => {
	it('is the newest training that went live, whatever came after it', () => {
		const [live, ...older] = modelRunsFixture();
		expect(inUse([failedRunFixture(), ...(live ? [live] : []), ...older])?.id).toBe(6);
		expect(inUse([failedRunFixture()])).toBeNull();
	});

	it('is the small model that answers, also after a newer training of the larger one', () => {
		const [larger, ...older] = modelRunsFixture();
		if (!larger) throw new Error('no training');
		const small = { ...larger, id: 90, name: 'reader-202612311526' };
		const failed = { ...small, id: 91, went: 'failed' as const };
		expect(inUse([larger, failed, small, ...older])?.id).toBe(90);
	});
});

describe('totalsOf', () => {
	it('adds outcomes and labelled cases', () => {
		expect(totalsOf(newest)).toEqual({ cases: 608, after: 503, before: 465, always: 361 });
	});

	it('leaves the model before out when it was not asked the same cases', () => {
		const scores = { ...newest.scores };
		delete scores.before_labelled;
		expect(totalsOf({ ...newest, scores })?.before).toBeNull();
		expect(totalsOf(failedRunFixture())).toBeNull();
	});
});

describe('changesOf', () => {
	it('counts the scores that moved each way', () => {
		expect(changesOf(newest.questions)).toEqual({ better: 12, worse: 2 });
	});

	it('is null when nothing was compared, and not when nothing moved', () => {
		const same = { set: 'test' as const, question: 'a/b', cases: 3, always_the_same: 2 };
		expect(changesOf(smallRunFixture().questions)).toBeNull();
		expect(changesOf([])).toBeNull();
		expect(changesOf([{ ...same, before: 2, after: 2 }])).toEqual({ better: 0, worse: 0 });
	});
});

describe('examplesOf', () => {
	it('counts all cases it learned from, and says how many of them are new', () => {
		const { outcomes = 0, labels = 0 } = newest.examples;
		expect(examplesOf(newest)).toEqual({
			count: outcomes + labels,
			note: `${newest.examples.new} of them new`
		});
	});

	it('adds what the larger model answered for the small one', () => {
		const small = smallRunFixture();
		expect(examplesOf(small)).toEqual({ count: 20800, note: '+ 3,000 from mike-decisions' });
		expect(examplesOf({ ...small, examples: { outcomes: 5, labels: 4 } })).toEqual({
			count: 9,
			note: null
		});
	});

	it('shows nothing when the cases were not counted', () => {
		expect(examplesOf({ ...newest, examples: { new: 7 } })).toEqual({ count: null, note: null });
		expect(examplesOf({ ...newest, examples: { taught: 7 } })).toEqual({ count: null, note: null });
	});
});

describe('reasonOf', () => {
	const because = (why: string | null) => reasonOf({ ...failedRunFixture(), why });

	it('starts with a capital, but keeps the small letter of the name of either model', () => {
		expect(because('12:04:31 the past calls could not be read')).toBe(
			'The past calls could not be read'
		);
		expect(because('mike-decisions-20261223 could not be put live')).toMatch(/^mike-/);
		expect(because('reader-202612311715: its training failed')).toMatch(/^reader-/);
	});

	it('says when a failure has no reason, and nothing of a training that went well', () => {
		expect(because(null)).toBe('No reason was recorded.');
		expect(because('training failed')).toBe('No reason was recorded.');
		expect(reasonOf(newest)).toBeNull();
	});
});

describe('scoreGroups', () => {
	it('puts what got worse first and keeps a question without a score before apart', () => {
		const groups = scoreGroups([
			...newest.questions,
			{ set: 'test', question: 'a/new', cases: 3, always_the_same: 2, after: 3 }
		]);
		expect(groups.map((g) => [g.key, g.rows.length])).toEqual([
			['worse', 2],
			['better', 12],
			['same', 2],
			['unknown', 1]
		]);
		expect(groups[0]?.rows.map((r) => r.question)).toEqual([
			'turn_judge/finished',
			'skill_trigger/skill'
		]);
	});
});

describe('pointRuns', () => {
	it("holds one point's questions, each with its trainings newest first", () => {
		const groups = pointRuns(modelRunsFixture(), 'turn_judge');
		expect(groups.map((g) => [g.axis, g.set])).toEqual([
			['finished', 'test'],
			['reaction', 'test'],
			['reaction', 'labelled']
		]);
		expect(groups[0]?.runs.map((r) => r.run.id)).toEqual([6, 5, 2, 1, 0]);
		expect(pointRuns(modelRunsFixture(), 'turn')).toEqual([]);
	});
});

describe('secondsOf', () => {
	it('needs a start', () => {
		expect(secondsOf(newest)).toBe(134 * 60);
		expect(secondsOf({ ...newest, started_at: null })).toBeNull();
	});
});
