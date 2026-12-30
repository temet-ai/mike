import { describe, expect, it } from 'vitest';
import type { LabelSource } from '$lib/api/decisions';
import { detailFixture } from './__fixtures__/points';
import { groupOf, provenSources, sourceGroups, trainingGroups } from './learning';

const judge = detailFixture('turn_judge');

describe('the evidence of a point', () => {
	it('gives every source one row, with the answers of a question in one order', () => {
		const [first] = judge.training;
		if (!first) throw new Error('No example in the fixture');
		const row = (source: string, target: string, answered: number, right: number) => ({
			...first,
			source,
			target,
			window_answered: answered,
			window_answered_right: right
		});
		const rows = provenSources([
			row('a', 'none', 5, 2),
			row('a', 'm10', 3, 3),
			row('a', 'm2', 4, 4),
			row('b', 'm2', 1, 0),
			row('b', 'm7', 0, 0)
		]);
		expect(rows.map((r) => [r.source, r.right, r.total])).toEqual([
			['a', 9, 12],
			['b', 0, 1]
		]);
		expect(rows.map((r) => r.answers.map((a) => [a.answer, a.right, a.wrong]))).toEqual([
			[
				['m2', 4, 0],
				['m10', 3, 0],
				['none', 2, 3]
			],
			[
				['m2', 0, 1],
				['m10', 0, 0],
				['none', 0, 0]
			]
		]);
	});

	it('merges sources that differ only by question', () => {
		const [source] = judge.sources;
		if (!source) throw new Error('No source in the fixture');
		const [same, ...others] = sourceGroups([
			source,
			{ ...source, axis: 'reaction' },
			{ ...source, axis: 'done', observes: 'Something else.' },
			{ ...source, axis: '*', source: 'other' }
		]);
		expect(same?.reads.map((read) => read.axes)).toEqual([['corrected', 'reaction'], ['done']]);
		expect(same?.reason).toBe(source.reason);
		expect(others.map((group) => group.source)).toEqual(['other']);
		expect(sourceGroups([source, { ...source, reason: 'Another.' }])[0]?.reason).toBeNull();
	});

	it('names a question once', () => {
		const [group, ...rest] = trainingGroups(judge.training);
		expect(rest).toEqual([]);
		expect(group?.rows).toHaveLength(3);
	});
});

describe('groupOf', () => {
	it('reads the writer when the server names no group, and never calls it proof', () => {
		const label = (writer: string) =>
			groupOf({ ...judge.label_sources[0], writer, group: undefined } as unknown as LabelSource);
		expect(['claude', 'jev', 'operator', 'git', 'our_model'].map(label)).toEqual([
			'agreement',
			'agreement',
			'partial',
			'partial',
			'unknown'
		]);
	});
});
