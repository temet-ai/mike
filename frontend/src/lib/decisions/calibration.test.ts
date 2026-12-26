import { describe, expect, it } from 'vitest';
import type { DecisionPointRow, PointScore } from '$lib/api/decisions';
import { ENDED_AREA, groupByArea } from './areas';
import { formatMs, formatSpend, hasHistory, matchesFilter, windowFacts } from './calibration';
import { calibrationFixture } from './__fixtures__/calibration';

const points = calibrationFixture().points;

function row(point: string): DecisionPointRow {
	const found = points.find((p) => p.point === point);
	if (!found) throw new Error(`No ${point} in the fixture`);
	return found;
}

function scoreOf(point: string): PointScore {
	return row(point).score as PointScore;
}

describe('calibration helpers', () => {
	it('gives the 14-day figures, leaving out the ones at zero', () => {
		const facts = windowFacts(scoreOf('correction_classifier'));
		expect(facts.map((f) => [f.label, f.value])).toEqual([
			['Applied', '1,474 (73%)'],
			['Failed', '85 (4%)'],
			['Not sent', '84'],
			['95% answered within', '757 ms'],
			['Spend', '$0.0519'],
			['Labels needed', '30 more']
		]);
	});

	it('names unreadable and declined answers and the AUROC when there are any', () => {
		const score = scoreOf('skill_trigger');
		const counts = { ...score.counts, schema_errors: 1, question_refusals: 3 };
		const facts = windowFacts({ ...score, counts });
		expect(facts.map((f) => f.label)).toEqual([
			'Applied',
			'Failed',
			'Unreadable answers',
			'Questions the model declined',
			'95% answered within',
			'AUROC',
			'Spend'
		]);
		expect(facts.find((f) => f.label === 'AUROC')?.value).toBe('0.74');
	});

	it('formats times and spend', () => {
		expect([null, 0.4, 774.5, 1865].map(formatMs)).toEqual(['—', '<1 ms', '775 ms', '1,865 ms']);
		expect(formatSpend(0.0123)).toBe('$0.0123');
	});

	it('has history once a point has a week', () => {
		expect(hasHistory(points)).toBe(true);
		expect(hasHistory([row('gate_blame'), { ...row('turn_judge'), weekly: undefined }])).toBe(
			false
		);
	});

	it('filters by label and point id', () => {
		expect(matchesFilter(row('turn_judge'), 'JUDGE')).toBe(true);
		expect(matchesFilter(row('turn_judge'), 'turn_j')).toBe(true);
		expect(matchesFilter(row('turn_judge'), 'lesson')).toBe(false);
		expect(matchesFilter(row('turn_judge'), '  ')).toBe(true);
	});

	it('puts the points no code asks any more in a last group', () => {
		const last = groupByArea(points).at(-1);
		expect(last?.area).toEqual(ENDED_AREA);
		expect(last?.rows.every((r) => r.label === null)).toBe(true);
		expect(last?.rows.map((r) => r.point)).toContain('verifier_precheck');
	});
});
