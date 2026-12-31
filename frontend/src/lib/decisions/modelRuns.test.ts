import { describe, expect, it } from 'vitest';
import { failedRunFixture, modelRunsFixture } from './__fixtures__/modelRuns';
import { inUse, pointRuns, scoreGroups, secondsOf, totalsOf } from './modelRuns';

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
