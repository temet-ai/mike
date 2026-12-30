import { describe, expect, it } from 'vitest';
import type { AnswererWeek, DecisionPointRow } from '$lib/api/decisions';
import { calibrationFixture, splitCalibrationFixture } from './__fixtures__/calibration';
import {
	answerersOf,
	detailLines,
	hasSplitLabels,
	pointWeeks,
	weekHeading,
	type WeekLabels
} from './weekly';

const { points, weeks = [], lesson_holds: holds = [] } = calibrationFixture();

function row(point: string): DecisionPointRow {
	const found = points.find((p) => p.point === point);
	if (!found) throw new Error(`No ${point} in the fixture`);
	return found;
}

function linesOf(point: string) {
	return detailLines(row(point), weeks, holds);
}

/** Each line's label, then per answerer its name and what its cells say. */
function shown(point: string, key: string) {
	const line = linesOf(point).find((l) => l.key === key);
	return line?.rows.map((r) => [
		r.answerer?.name ?? null,
		...r.cells.map((c) => (typeof c === 'string' ? c : c.total > 0 ? `${c.right}/${c.total}` : ''))
	]);
}

describe('week dates', () => {
	it('keeps the Monday in any time zone', () => {
		const [first, second, third] = weeks.map(weekHeading);
		expect([first, second, third]).toEqual(['2 Nov', '9 Nov', '16 Nov']);
	});
});

describe('answerersOf', () => {
	it('puts Jev first and shortens a model name to its last part', () => {
		const weekly = ['z/other', 'code_rule', 'jev', 'code_rule'].map(
			(answerer) => ({ answerer }) as AnswererWeek
		);
		expect(answerersOf(weekly)).toEqual([
			{ id: 'jev', name: 'Jev' },
			{ id: 'code_rule', name: 'code_rule' },
			{ id: 'z/other', name: 'other' }
		]);
	});
});

describe('pointWeeks', () => {
	const linesFor = (point: string, labels: WeekLabels, report = calibrationFixture()) =>
		pointWeeks(report.points.find((p) => p.point === point)?.weekly ?? [], weeks, labels);

	it('says each week in words', () => {
		const [jev] = linesFor('skill_trigger', 'mixed');
		expect(jev?.cells[0]).toMatchObject({ asked: false, title: 'Week of 2 November: no calls' });
		expect(jev?.cells[3]).toMatchObject({
			right: 300,
			total: 378,
			title: 'Week of 23 November: 300 of 378 matched'
		});
		const [prod] = linesFor('prod_detect', 'mixed');
		expect(prod?.cells[6]).toMatchObject({
			asked: true,
			title: 'Week of 14 December: 816 calls, no labels'
		});
	});

	it('gives each answerer its own line', () => {
		const lines = linesFor('session_judge', 'mixed');
		expect(lines.map((l) => l.answerer.name)).toEqual(['Jev', 'learned model']);
		expect(lines[1]?.cells[1]?.asked).toBe(false);
	});

	it('tells Claude from later events once the server does', () => {
		const report = splitCalibrationFixture();
		expect(hasSplitLabels(report.points)).toBe(true);
		expect(hasSplitLabels(points)).toBe(false);
		const [claude] = linesFor('change_author', 'claude', report);
		expect(claude?.cells[1]).toMatchObject({
			kind: 'share',
			total: 50,
			title: 'Week of 9 November: the same answer as Claude 50 of 50 times'
		});
		const clues = linesFor('session_judge', 'events', report).find(
			(l) => l.answerer.name === 'learned model'
		);
		expect(clues?.cells[3]).toEqual({
			kind: 'clues',
			for: 103,
			against: 9,
			asked: true,
			title: 'Week of 23 November: 103 for, 9 against'
		});
	});
});

describe('detailLines', () => {
	it('shows only the lines that have something to say', () => {
		expect(linesOf('turn_judge').map((l) => l.label)).toEqual([
			'Calls',
			'Median time',
			'Same answer when the judge was unsure',
			'Labels by Claude',
			'Same answer on corrections',
			'Same answer on corrections, judge unsure',
			'Answers by the local model',
			'Median time of the local model',
			'Turns decided by the local model'
		]);
		expect(linesOf('lesson_supply').map((l) => l.label)).toEqual([
			'Calls',
			'Median time',
			'Labels by Claude',
			"Own model's labels",
			'Labels by several writers',
			'Held lessons sent anyway',
			'Label agreed with holding'
		]);
		expect(linesOf('gate_blame')).toEqual([]);
	});

	it('shows a track only where a rate could have come', () => {
		const unsure = linesOf('turn_judge').find((l) => l.key === 'unsure');
		expect(unsure?.kind === 'rate' && unsure.rows[0]?.cells.some((c) => c.asked && !c.total)).toBe(
			false
		);
		const held = linesOf('lesson_supply').find((l) => l.key === 'held-right');
		expect(held?.kind === 'rate' && held.rows[0]?.cells[6]).toMatchObject({
			asked: true,
			title: 'Week of 14 December: 12 sent, none judged'
		});
	});

	it('writes one line when two answerers agree in the weeks they share, else one each', () => {
		expect(shown('session_judge', 'calls')).toEqual([
			[null, '', '67', '552', '1,118', '2,117', '', '', '']
		]);
		expect(shown('session_judge', 'median')).toEqual([
			['Jev', '', '502 ms', '504 ms', '487 ms', '497 ms', '', '', ''],
			['learned model', '', '', '', '<1 ms', '<1 ms', '', '', '']
		]);
		expect(shown('verifier_precheck', 'calls')?.map((r) => r[0])).toEqual(['Jev', 'code_rule']);
	});

	it("counts the labels mike's own model wrote apart, and in no rate", () => {
		const name = 'qwen3-4b-decisions-2';
		expect(shown('lesson_supply', 'writer-our_model')).toEqual([
			[name, '', '', '', '', '', '', '', '3']
		]);
	});

	it('gives the share of one kind of label only, and none where the server mixes them', () => {
		const rates = (report: DecisionPointRow[]) =>
			report.flatMap((point) =>
				detailLines(point, weeks, holds)
					.filter((l) => l.kind === 'rate' && !/^(local|held|unsure)/.test(l.key))
					.map((l) => l.label)
			);
		expect(rates(points)).toEqual([]);
		expect([...new Set(rates(splitCalibrationFixture().points))]).toEqual([
			'Same answer as Claude'
		]);
	});

	it('names the one answerer a line is about when the other has nothing on it', () => {
		expect(shown('verifier_precheck', 'writer-claude')).toEqual([
			['Jev', '', '42', '8', '', '', '', '', '']
		]);
	});

	it('puts the local model beside Jev, each on its own line even when their figures agree', () => {
		expect(shown('turn_judge', 'local-checked')).toEqual([
			['Jev', '', '', '', '', '', '', '55/68', ''],
			['Local model', '', '', '', '', '', '', '55/68', '']
		]);
		expect(shown('turn_judge', 'local-unsure')).toEqual([
			['Jev', '', '', '', '', '', '', '9/14', ''],
			['Local model', '', '', '', '', '', '', '10/14', '']
		]);
		expect(shown('turn_judge', 'local-median')).toEqual([
			[null, '', '', '', '', '', '', '94 ms', '94 ms']
		]);
		expect(shown('turn_judge', 'local-answered')).toEqual([
			[null, '', '', '', '', '', '', '640', '310']
		]);
		expect(shown('turn_judge', 'local-decided')).toEqual([
			[null, '', '', '', '', '', '', '', '286']
		]);
	});

	it('says of a week of shared turns how many there were, and does not call them calls', () => {
		const line = linesOf('turn_judge').find((l) => l.key === 'local-checked');
		if (line?.kind !== 'rate') throw new Error('No line of shared turns');
		expect(line.rows[0]?.cells.slice(5).map((cell) => cell.title)).toEqual([
			'Week of 7 December: no turns answered by both',
			'Week of 14 December: 55 of 68 matched',
			'Week of 21 December: 310 turns answered by both, no labels'
		]);
	});

	it('names the local models when more than one answered', () => {
		const judge = row('turn_judge');
		const [jev, local] = judge.local_answers ?? [];
		if (!jev || !local) throw new Error('No local answers in the fixture');
		const local_answers = [jev, local, { ...local, answerer: 'made-up/small-judge-2' }];
		const answered = detailLines({ ...judge, local_answers }, weeks, holds).find(
			(l) => l.key === 'local-answered'
		);
		expect(answered?.rows.map((r) => r.answerer?.name)).toEqual(['small-judge-1', 'small-judge-2']);
	});

	it('does not take Claude, who judges the rest of the turn, for a local model', () => {
		const judge = row('turn_judge');
		const [jev, local] = judge.local_answers ?? [];
		if (!jev || !local) throw new Error('No local answers in the fixture');
		const local_answers = [{ ...jev, answerer: 'claude/sonnet' }, local];
		const lines = detailLines({ ...judge, local_answers }, weeks, holds);
		const names = (key: string) =>
			lines.find((l) => l.key === key)?.rows.map((r) => r.answerer?.name ?? null);
		expect(names('local-checked')).toEqual(['Claude sonnet', 'Local model']);
		expect(names('local-answered')).toEqual([null]);
	});

	it('leaves out of the unsure turns whoever judged none of them', () => {
		const judge = row('turn_judge');
		const [jev, local] = judge.local_answers ?? [];
		if (!jev || !local) throw new Error('No local answers in the fixture');
		const claude = { ...jev, answerer: 'claude/sonnet', unsure: 0, unsure_right: 0 };
		const lines = detailLines({ ...judge, local_answers: [jev, claude, local] }, weeks, holds);
		const names = lines.find((l) => l.key === 'local-unsure')?.rows.map((r) => r.answerer?.name);
		expect(names).toEqual(['Jev', 'Local model']);
	});

	it('shows only the local lines that have figures, and none from an older server', () => {
		const judge = row('turn_judge');
		const keys = (local_answers: DecisionPointRow['local_answers']) =>
			detailLines({ ...judge, local_answers }, weeks, holds)
				.map((l) => l.key)
				.filter((key) => key.startsWith('local-'));
		expect(keys(undefined)).toEqual([]);
		expect(keys(judge.local_answers?.slice(2))).toEqual([
			'local-answered',
			'local-median',
			'local-decided'
		]);
	});
});
