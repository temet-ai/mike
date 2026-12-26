import { describe, expect, it } from 'vitest';
import type { Activation, Fit, LabelSource } from '$lib/api/decisions';
import { detailFixture, without } from './__fixtures__/points';
import {
	activationText,
	byPhase,
	changeLines,
	fitCases,
	fitDifference,
	fitWindows,
	groupOf,
	isMet,
	provenSources,
	sourceGroups,
	trainingGroups
} from './learning';

const judge = detailFixture('turn_judge');

describe('changeLines', () => {
	it('puts models and moves in one list and marks only what went back', () => {
		const lines = changeLines(judge.activations, judge.moves);
		const text = lines.map((l) => `${l.reversed ? 'Reversed ' : ''}${l.text}`);
		expect(lines).toHaveLength(6);
		expect(lines.map((l) => Date.parse(l.at))).toEqual(
			[...lines.map((l) => Date.parse(l.at))].sort((a, b) => b - a)
		);
		expect(text.filter((t) => t.startsWith('Reversed'))).toEqual([
			'Reversed corrected: model 10 taken out of use. Did worse in use. Right on 30 of 44 since it was put in use, before 38.',
			'Reversed Whether a turn was corrected: Jev took over from the local model (small-judge-1) on 20 December 2026.'
		]);
		expect(text[0]).toContain('decided by the local model');
	});

	it('names every cause but the one the reason already tells', () => {
		const [first] = judge.activations;
		if (!first) throw new Error('No activation in the fixture');
		const said = (cause: Activation['cause']) => activationText({ ...first, cause, reason: 'Why' });
		expect(said('better')).toBe('corrected: model 12 chosen. Why.');
		expect(said('faster')).toBe('corrected: model 12 chosen. Same answers, faster. Why.');
		expect(said('by_hand')).toBe('corrected: model 12 chosen. By hand. Why.');
		expect(activationText({ ...first, axis: '*', reason: 'right on 5 of 6' })).toBe(
			'every question: model 12 chosen. Right on 5 of 6.'
		);
		const out = { ...first, artifact_id: null, previous_id: 12, reason: 'Why' };
		expect(activationText({ ...out, cause: 'by_hand' })).toBe(
			'corrected: model 12 taken out of use. Taken back by hand. Why.'
		);
	});

	it('marks an earlier model that comes back', () => {
		const [first] = judge.activations;
		if (!first) throw new Error('No activation in the fixture');
		const back = {
			...first,
			id: 9,
			key: 'use-9',
			artifact_id: 10,
			previous_id: 12,
			at: '2026-12-26T17:00:00Z'
		};
		const [line] = changeLines([...judge.activations, back], []);
		expect(line).toMatchObject({ reversed: true });
		expect(line?.text).toMatch(/^corrected: model 10 replaced model 12\./);
	});
});

describe('fits and examples', () => {
	it('gives the difference in points with its interval, and none without both shares', () => {
		expect(judge.fits.map(fitDifference)).toEqual([
			'Difference +15 points, 97.5% interval +6 to +24',
			'Difference +1.9 points. With mistakes weighed by cost +3.1, 95% interval -5 to +9',
			null
		]);
		const [fit] = judge.fits;
		if (!fit) throw new Error('No fit in the fixture');
		expect(fitDifference(without(without(fit, 'gain'), 'certainty'))).toBe(
			'Difference +15 points, interval +6 to +24'
		);
		const older = { ...judge.fits[0], before: undefined } as unknown as Fit;
		expect(fitDifference(older)).toBeNull();
	});

	it('says when the cases are from and how they were divided', () => {
		const [fit] = judge.fits;
		if (!fit) throw new Error('No fit in the fixture');
		expect(fitWindows(fit)).toBe(
			'Training 20 Nov 2026 to 9 Dec 2026, tested on 15 Dec 2026 to 25 Dec 2026'
		);
		expect(fitWindows({ ...fit, windows: {} })).toBeNull();
		expect(fitCases({ ...fit, reserved: null })).toBe(
			'Cases: 251 to train, 101 to set its chances, 60 to test'
		);
	});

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

describe('what a fit needs', () => {
	it('goes by phase', () => {
		expect(byPhase(judge.needs).map((need) => need.phase)).toEqual([
			'train',
			'calibration',
			'test'
		]);
	});

	it('is met by enough cases, unless the test found otherwise', () => {
		const [need] = judge.needs;
		if (!need) throw new Error('No requirement in the fixture');
		const met = (have: number | null, want: number | null, proof: string | null = null) =>
			isMet({ ...need, have, want, proof });
		expect([met(20, 20), met(19, 20), met(null, 20), met(5, null)]).toEqual([
			true,
			false,
			false,
			true
		]);
		expect([met(80, 75, 'loses_too_much'), met(80, 75, 'proven')]).toEqual([false, true]);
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
