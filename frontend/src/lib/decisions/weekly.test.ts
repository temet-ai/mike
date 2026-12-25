import { describe, expect, it } from 'vitest';
import type { AnswererWeek, DecisionPointRow } from '$lib/api/decisions';
import { calibrationFixture } from './__fixtures__/calibration';
import { answerersOf, checkedRows, detailLines, weekHeading, weekTip } from './weekly';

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
		expect(weekTip('2026-11-23', false)).toBe('Monday 23 November to Sunday 29 November.');
		expect(weekTip('2026-11-30', false)).toBe('Monday 30 November to Sunday 6 December.');
		expect(weekTip('2026-12-21', true)).toBe('The week so far, from Monday 21 December.');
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

describe('checkedRows', () => {
	it('says each week in words', () => {
		const [jev] = checkedRows(row('skill_trigger').weekly ?? [], weeks);
		expect(jev?.cells[0]).toMatchObject({ asked: false, title: 'Week of 2 November: no calls' });
		expect(jev?.cells[3]).toMatchObject({
			right: 300,
			total: 378,
			title: 'Week of 23 November: 300 of 378 right'
		});
		const [prod] = checkedRows(row('prod_detect').weekly ?? [], weeks);
		expect(prod?.cells[6]).toMatchObject({
			asked: true,
			title: 'Week of 14 December: 816 calls, no labels'
		});
	});

	it('gives each answerer its own line', () => {
		const lines = checkedRows(row('session_judge').weekly ?? [], weeks);
		expect(lines.map((l) => l.answerer.name)).toEqual(['Jev', 'learned']);
		expect(lines[1]?.cells[1]?.asked).toBe(false);
	});
});

describe('detailLines', () => {
	it('shows only the lines that have something to say', () => {
		expect(linesOf('turn_judge').map((l) => l.label)).toEqual([
			'Calls',
			'Median time',
			'Right when Jev was unsure',
			'Labels by Claude'
		]);
		expect(linesOf('lesson_supply').map((l) => l.label)).toEqual([
			'Calls',
			'Median time',
			'Right, all labels',
			'Labels by Claude',
			'Labels by several writers',
			'Held lessons sent anyway',
			'Holding was right'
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
			['learned', '', '', '', '<1 ms', '<1 ms', '', '', '']
		]);
		expect(shown('verifier_precheck', 'calls')?.map((r) => r[0])).toEqual(['Jev', 'code_rule']);
	});

	it('names the one answerer a line is about when the other has nothing on it', () => {
		expect(shown('verifier_precheck', 'writer-claude')).toEqual([
			['Jev', '', '42', '8', '', '', '', '', '']
		]);
	});
});
