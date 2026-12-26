import { describe, expect, it } from 'vitest';
import type { CurveStep, Fit, PointDetail, SelectedModel } from '$lib/api/decisions';
import { without } from './__fixtures__/points';
import { curveOf, fitOf, needsOf, NOTHING_LEARNED, PROGRESS_POINTS } from './__fixtures__/progress';
import {
	barKind,
	barToBeat,
	chanceOf,
	curveSentence,
	firstChoice,
	fitName,
	fitResult,
	fitsLeftOut,
	fitsSince,
	fixedAnswer,
	hasBars,
	laterFate,
	leadOf,
	listed,
	mayPrintShare,
	newerPreview,
	questionsOf,
	resultNote,
	resultOf,
	rowHeight,
	secondColumn,
	settled,
	sharedTerms,
	shareWords,
	shortestTerms,
	testCases,
	testedOf,
	testKindNotes,
	testKindWords,
	testSizeWords,
	termWords,
	uncompared,
	unmeasuredReasons
} from './progress';
import { helpOf } from './progressHelp';

const question = { variant: 'judge_v1', axis: 'happened' };
const day = (n: number) => `2026-12-${String(n).padStart(2, '0')}T08:00:00Z`;
const fit = (n: number, change: Partial<Fit> = {}) => fitOf(question, day(n), change);
const tested = (n: number, decision: Fit['decision'], change: Partial<Fit> = {}) =>
	fit(n, {
		decision,
		before: { right: 49, total: 60 },
		after: { right: 55, total: 60 },
		artifact_id: n,
		...change
	});
const modelOf = (n: number, change: Partial<SelectedModel> = {}): SelectedModel => ({
	...question,
	model: n,
	digest: null,
	since: day(20),
	reason: '',
	kind: 'shared',
	...change
});
type Three = (number | null)[];
/** Three steps on one test of 24 cases. */
const steps = (last: number, same: Three, best: Three = [null, null, null]): CurveStep[] =>
	curveOf(
		[
			[25, 5, 10, 12, same[0] ?? null, 0.7],
			[50, 10, 20, 14, same[1] ?? null, 0.6],
			[100, 20, 40, last, same[2] ?? null, 0.5]
		],
		24,
		24,
		20
	).map((step, at) => ({ ...step, best_fixed: best[at] ?? null }));
/** One step, against a bar that is known to be the highest. */
const ending = (right: number, tested: number, best: number) =>
	curveOf([[100, 20, 40, right, best, 0.5]], tested, tested, 9);

describe('the bar to beat', () => {
	it('is the most any fixed answer gets, whatever the more common answer of the training got', () => {
		const both = steps(12, [8, 8, 8], [16, 16, 16]);
		expect(barToBeat(both)).toEqual({ right: 16, highest: true });
		expect(both.map(fixedAnswer)).toEqual([16, 16, 16]);
		expect(barToBeat(steps(12, [null, null, null], [null, 16, null]))).toEqual({
			right: 16,
			highest: true
		});
	});

	it('is the best that the more common answer gets at any step where the most is not recorded', () => {
		const older = steps(20, [16, null, 8]);
		expect(barToBeat(older)).toEqual({ right: 16, highest: true });
		expect(older.map(fixedAnswer)).toEqual([16, null, 8]);
	});

	it('says when another fixed answer may get more than the one that is known', () => {
		expect(barToBeat(steps(20, [8, null, 11]))).toEqual({ right: 11, highest: false });
		// Of 24 cases it gets 12, so no other answer can have more than the other 12.
		expect(barToBeat(steps(20, [12, 8, 8]))).toEqual({ right: 12, highest: true });
	});

	it('is missing where the fit has neither figure', () => {
		expect(barToBeat(steps(20, [null, null, null]))).toBeNull();
		expect(barToBeat([])).toBeNull();
		const [first] = steps(20, [null, null, null]);
		if (!first) throw new Error('No step');
		expect(barToBeat([without(first, 'best_fixed')])).toBeNull();
	});
});

describe('the chance of a lead by luck', () => {
	it('adds up the exact chances of a coin', () => {
		expect(chanceOf(8, 10, 5)).toBeCloseTo(56 / 1024, 12);
		expect(chanceOf(9, 10, 5)).toBeCloseTo(11 / 1024, 12);
		expect(chanceOf(10, 10, 5)).toBeCloseTo(1 / 1024, 12);
		expect(chanceOf(1, 2, 1)).toBeCloseTo(0.75, 12);
	});

	it('is certain or impossible at its ends, and holds for a large test', () => {
		expect(chanceOf(0, 24, 16)).toBe(1);
		expect(chanceOf(24, 24, 24)).toBe(1);
		expect(chanceOf(1, 24, 0)).toBe(0);
		expect(chanceOf(25, 24, 16)).toBe(0);
		expect(chanceOf(1, 24, 16)).toBeCloseTo(1, 9);
		// About half of all tries reach the middle, also where the first terms are far too small to hold.
		expect(chanceOf(2500, 5000, 2500)).toBeGreaterThan(0.5);
		expect(chanceOf(2500, 5000, 2500)).toBeLessThan(0.51);
		expect(chanceOf(2000, 3000, 1900)).toBeLessThan(0.001);
	});

	it('calls a lead clear only under 5 in 100, and never under 10 cases', () => {
		// 20 of 24 has a chance of 5.9 in 100 against 16, and 21 of 24 one of 2.0.
		expect(leadOf(ending(20, 24, 16))).toBe('close');
		expect(leadOf(ending(21, 24, 16))).toBe('clear');
		expect(leadOf(ending(8, 10, 5))).toBe('close');
		expect(leadOf(ending(9, 10, 5))).toBe('clear');
		expect(chanceOf(9, 9, 5)).toBeLessThan(0.01);
		expect(leadOf(ending(9, 9, 5))).toBe('close');
		expect(leadOf(ending(5, 9, 5))).toBe('level');
	});
});

describe('the sentence under a curve', () => {
	it('says that nothing is learned at the bar and below it', () => {
		expect(curveSentence(steps(12, [8, 8, 8], [16, 16, 16]), 'whole')).toBe(
			'12 of 24 right. Always giving the same answer gets up to 16 of 24, so nothing is learned yet.'
		);
		expect(curveSentence(ending(16, 24, 16), 'whole')).toMatch(/so nothing is learned yet\.$/);
	});

	it('says the same of the lessons of 26 December, whose training answer changed', () => {
		expect(NOTHING_LEARNED.map((s) => [s.right, s.right_if_same, s.best_fixed])).toEqual([
			[null, null, null],
			[16, 16, 16],
			[16, 8, 16]
		]);
		expect(leadOf(NOTHING_LEARNED)).toBe('level');
		expect(curveSentence(NOTHING_LEARNED, 'lessons')).toBe(
			'16 of 24 right. Always giving the same answer gets up to 16 of 24, so nothing is learned yet.'
		);
	});

	it('calls a small lead too close to tell', () => {
		expect(curveSentence(ending(17, 24, 16), 'whole')).toBe(
			'17 of 24 right. Always giving the same answer gets up to 16 of 24. That is too close to tell.'
		);
		expect(curveSentence(ending(9, 9, 5), 'whole')).toMatch(/That is too close to tell\.$/);
	});

	it('gives both counts of a clear lead, and never says more of it', () => {
		const said = curveSentence(ending(22, 24, 16), 'whole');
		expect(said).toBe('22 of 24 right. Always giving the same answer gets up to 16 of 24.');
		expect(said).not.toMatch(/better|improved|learned|\bup\b(?! to)|%/);
	});

	it('does not say that anything was learned without a figure, or above one that may not be the most', () => {
		expect(curveSentence(steps(24, [null, null, null]), 'unknown')).toBe(
			'24 of 24 right. There is no figure for always giving the same answer, so this does not show whether anything was learned.'
		);
		expect(curveSentence(steps(24, [8, 8, 8]), 'whole')).toBe(
			'24 of 24 right. Always giving the same answer gets 8 of 24 or more, so this does not show whether anything was learned.'
		);
		expect(curveSentence(steps(8, [8, 8, 8]), 'whole')).toMatch(
			/gets 8 of 24 or more, so nothing is learned yet\.$/
		);
	});

	it('names the cases when they do not all stand for the point', () => {
		const lead = ending(22, 24, 16);
		expect(curveSentence(lead, 'mixed')).toMatch(/^22 of 24 right on a mix of cases\. Always/);
		expect(curveSentence(lead, 'part')).toMatch(/^22 of 24 hard or partial cases right\. Always/);
	});

	it('goes by the last step that was measured', () => {
		const [first, second, last] = steps(17, [13, 13, 13]);
		if (!first || !second || !last) throw new Error('No steps');
		const missing = {
			...last,
			right: null,
			tested: null,
			right_if_same: null,
			best_fixed: null,
			why: 'too few'
		};
		expect(curveSentence([first, second, missing], 'whole')).toMatch(/^14 of 24 right\./);
		expect(curveSentence([missing], 'whole')).toBeNull();
		expect(
			unmeasuredReasons([
				{ ...missing, percent: 25 },
				{ ...missing, percent: 50 }
			])
		).toEqual([{ of: '25%, 50%', why: 'too few' }]);
	});
});

describe('the kinds of test', () => {
	const of = (whole: number, part: number) => testedOf(fit(1, { tested_on: { whole, part } }));

	it('tells cases for the point from a mix and from hard ones', () => {
		expect([of(82, 0), of(40, 12), of(0, 21), of(0, 0)].map((t) => t.kind)).toEqual([
			'whole',
			'mixed',
			'part',
			'unknown'
		]);
		expect([of(82, 0), of(1, 12), of(0, 21), of(0, 0)].map(testKindWords)).toEqual([
			'82 cases that stand for the point',
			'A mix: 1 case that stands for the point, 12 hard or partial',
			'Hard or partial cases only',
			'Kind of test cases not recorded'
		]);
		expect([of(82, 0), of(40, 12), of(0, 21), of(0, 0)].map(testKindNotes)).toEqual([
			['for the point'],
			['40 for the point', '12 hard or partial'],
			['all hard or partial'],
			[]
		]);
	});

	it('reads the curve when the fit does not say, and nothing from an older mike', () => {
		const curve = curveOf([[100, 20, 40, 9, 8, 0.6]], 14, 4, 9);
		expect(testedOf(fit(1, { curve }))).toEqual({ kind: 'mixed', whole: 4, part: 10 });
		expect(testCases(fit(1, { curve }))).toBe(14);
		const older = without(without(fit(1, { test: 7 }), 'curve'), 'tested_on');
		expect(testedOf(older).kind).toBe('unknown');
		expect(testCases(older)).toBe(7);
	});

	it('goes by the key for lessons, whatever their fields say', () => {
		const lessons = testedOf(fit(1, { key: 'lessons:4', tested_on: { whole: 24, part: 0 } }));
		expect(lessons.kind).toBe('lessons');
		expect(testKindWords(lessons)).toBe('Only lessons that can be checked');
		expect(mayPrintShare(lessons.kind, 240)).toBe(false);
		expect(testSizeWords('lessons', 9)).toBe('9 separate session families in the test');
		expect(testSizeWords('whole', 1)).toBe('1 separate session or task in the test');
		expect(testSizeWords('whole', null)).toBeNull();
	});

	it('allows a percentage only for enough cases that stand for the point', () => {
		expect(mayPrintShare('whole', 10)).toBe(true);
		expect(mayPrintShare('whole', 9)).toBe(false);
		for (const kind of ['mixed', 'part', 'lessons', 'unknown'] as const)
			expect(mayPrintShare(kind, 500)).toBe(false);
		expect(shareWords({ right: 6, total: 9 })).toEqual({ main: '6 of 9', cases: null });
		expect(shareWords({ right: 74, total: 82 })).toEqual({ main: '90%', cases: '74 of 82' });
	});
});

describe('questions and their groups', () => {
	const groups = (point: PointDetail) =>
		Object.fromEntries(questionsOf(point).map((q) => [q.axis, q.group]));

	it('is tested with one fit that was tested, too few with none, and unfitted without a fit', () => {
		const point = PROGRESS_POINTS.turn_judge();
		const needs = needsOf({ variant: 'turn_judge_v4', axis: 'new' }, null, null, null);
		expect(groups({ ...point, needs })).toEqual({
			backed_by_a_check: 'tested',
			check_happened: 'tested',
			corrected: 'tested',
			delivery: 'few',
			done: 'tested',
			finds_fault: 'few',
			new: 'none',
			reaction: 'tested',
			shipment_happened: 'tested'
		});
		expect(questionsOf({ ...point, needs, fits: [] }).map((q) => q.axis)).toEqual(['new']);
	});

	it('counts the terms at the newest fit, by phase, and the cases from the examples', () => {
		const [first] = questionsOf(PROGRESS_POINTS.thread_pick());
		expect(first?.needs.map((need) => [need.phase, need.have])).toEqual([
			['train', 8],
			['calibration', 11],
			['test', 6]
		]);
		expect(first?.cases).toBe(52);
	});

	it('keeps groups and places through a refresh, and an old group with its old numbers', () => {
		const other = { variant: 'judge_v1', axis: 'asked' };
		const point = PROGRESS_POINTS.mail_reply_link();
		const before = questionsOf({ ...point, fits: [fit(2)], needs: [] });
		const after = questionsOf({
			...point,
			fits: [fit(2), tested(4, 'activated'), fitOf(other, day(4))],
			needs: []
		});
		expect(after.map((q) => [q.axis, q.group])).toEqual([
			['asked', 'few'],
			['happened', 'tested']
		]);
		const shown = settled(before, after);
		expect(shown.map((q) => [q.axis, q.group, q.fits.length])).toEqual([
			['happened', 'few', 1],
			['asked', 'few', 1]
		]);
		const again = questionsOf({ ...point, fits: [fit(2), fit(5)], needs: [] });
		expect(settled(before, again)[0]?.fits).toHaveLength(2);
	});

	it('puts equal terms in one row', () => {
		const rows = sharedTerms(questionsOf(PROGRESS_POINTS.supply_verdict()));
		expect(rows.map((row) => row.length)).toEqual([7, 2]);
	});
});

describe('the fits of a question', () => {
	it('opens on the newest that was tested, or on the newest when none was', () => {
		const [few, kept, last] = [fit(1), tested(2, 'kept'), fit(3)];
		expect(firstChoice([few, kept, last])).toBe(kept);
		expect(firstChoice([few, kept, tested(4, 'activated')])?.at).toBe(day(4));
		expect(firstChoice([few, last])).toBe(last);
		expect(firstChoice([])).toBeUndefined();
		expect(newerPreview([few, kept, last], kept)).toMatch(/^3 Dec \d\d:00 too few cases$/);
		expect(newerPreview([few, kept], kept)).toBeNull();
	});

	it('tells the five kinds of bar apart, and fills only the model that is still chosen', () => {
		const none = tested(3, 'kept', { before: null, after: null });
		const [chosen, replaced] = [tested(5, 'activated'), tested(1, 'activated')];
		const kinds = [chosen, replaced, tested(2, 'kept'), none, fit(4)].map((of) =>
			barKind(of, [modelOf(5)])
		);
		expect(kinds).toEqual(['chosen', 'past', 'not_chosen', 'none', 'few']);
		expect(barKind(chosen, [])).toBe('past');
		expect(barKind(chosen, undefined)).toBe('chosen');
		expect(barKind(tested(1, 'kept', { after: { right: 0, total: 0 } }), [])).toBe('none');
	});

	it('lists lesson fits, always with the one it was opened on', () => {
		const lessons = [1, 2, 3, 4, 5, 6, 7].map((n) => fit(n, { key: `lessons:${n}` }));
		expect(hasBars(lessons)).toBe(false);
		expect(hasBars([fit(1)])).toBe(true);
		const keys = (keep: string[]) => listed(lessons, keep).map((f) => f.id - (lessons[0]?.id ?? 0));
		expect(keys(['lessons:7'])).toEqual([6, 5, 4, 3, 2]);
		expect(keys(['lessons:1'])).toEqual([6, 5, 4, 3, 2, 0]);
	});

	it('names a fit, and what became of its model', () => {
		const chosen = tested(20, 'activated');
		expect(fitName(chosen)).toBe('20 December, chosen. Before 49 of 60, after 55 of 60.');
		expect(fitName(fit(2))).toBe('2 December, too few cases.');
		const model = modelOf(20);
		expect(laterFate(chosen, [model])).toBeNull();
		expect(laterFate(chosen, [{ ...model, model: 21 }])).toBe('later replaced');
		expect(laterFate(chosen, [{ ...model, axis: 'other' }])).toBe('taken out of use');
		expect(laterFate(chosen, undefined)).toBeNull();
		expect(laterFate(tested(3, 'kept'), [])).toBeNull();
		expect(fitName(chosen, [modelOf(21)])).toBe(
			'20 December, chosen, later replaced. Before 49 of 60, after 55 of 60.'
		);
		expect(uncompared({ ...chosen, tested_on: { whole: 64, part: 9 } })).toBe(4);
	});

	it('never calls a model chosen that cannot be used', () => {
		const damaged = tested(20, 'activated', { unusable: 'it was changed after it was stored' });
		expect(fitResult(damaged)).toBe("Can't be used: it was changed after it was stored");
		expect(resultOf(damaged)).toBe('not_chosen');
		expect(barKind(damaged, [])).toBe('not_chosen');
		expect(laterFate(damaged, [])).toBeNull();
		expect(fitName(damaged)).toMatch(/^20 December, can't be used: it was changed/);
		// It counts like one that was not chosen when the first fit is picked.
		expect(firstChoice([tested(19, 'activated'), damaged, fit(21)])).toBe(damaged);
		expect(firstChoice([damaged, tested(21, 'activated')])?.at).toBe(day(21));
		expect(fitResult(tested(20, 'activated', { unusable: null }))).toBe('Chosen');
		expect(fitResult(without(damaged, 'unusable'))).toBe('Chosen');
	});

	it('says when there can be more fits than were sent', () => {
		const many = Array.from({ length: 20 }, (_, i) => fit(i + 1));
		const now = Date.parse(day(26));
		expect(fitsSince(many, now)).toBe('20 newest fits since 1 Dec');
		expect(fitsSince([fit(2), fit(3)], now)).toBe('2 fits since 2 Dec');
		expect(fitsLeftOut(many)).toBe('The 20 newest fits of each question.');
		expect(fitsLeftOut([fit(1), fit(2)])).toBeNull();
		expect(fitsLeftOut(Array.from({ length: 10 }, () => many).flat())).toBe(
			'The 200 newest fits of this point.'
		);
	});

	it('gives every question of a group one width', () => {
		const of = (n: number) => ({
			key: String(n),
			...question,
			group: 'tested' as const,
			fits: Array.from({ length: n }, (_, i) => fit(i + 1)),
			needs: [],
			cases: null
		});
		expect([[1], [2, 1], [3], [4, 2], [5]].map((counts) => secondColumn(counts.map(of)))).toEqual([
			120, 170, 238, 306, 320
		]);
	});
});

describe('a model on trial', () => {
	it('made a model, is not chosen, and is told from a preview', () => {
		const candidate = tested(20, 'candidate');
		expect(resultOf(candidate)).toBe('candidate');
		expect(fitName(candidate)).toMatch(/^20 December, on trial, answers nothing yet\./);
		expect(barKind(candidate, [])).toBe('not_chosen');
		expect(resultNote(candidate, [])).toBe('answers nothing yet');
		expect(resultNote(tested(20, 'kept'), [])).toBeNull();
		expect(firstChoice([candidate, fit(21)])).toBe(candidate);
		expect(resultOf({ ...candidate, decision: 'insufficient' })).toBe('preview');
		expect(resultOf({ ...candidate, unusable: 'it cannot be read' })).toBe('not_chosen');
	});
});

describe('what a fit needs', () => {
	it('shows the parts that are furthest from met and counts the rest', () => {
		const needs = PROGRESS_POINTS.lesson_supply().fits[0]?.requirements ?? [];
		const { shown, more } = shortestTerms(needs);
		expect(shown.map((need) => need.have)).toEqual([9, 4, 2]);
		expect(more).toBe(5);
		const [first] = needs;
		if (!first) throw new Error('No requirement in the fixture');
		const failed = { ...first, have: 80, want: 75, proof: 'loses_too_much' };
		const met = { ...first, have: 20, want: 20, proof: null };
		expect(shortestTerms([met, met, met, failed]).shown).toContain(failed);
	});

	it('never writes a count that was not kept as a zero', () => {
		const [need] = needsOf(question, 1, 1, null);
		if (!need) throw new Error('No requirement in the fixture');
		expect(termWords(need, false)).toBe('needs 30');
		expect(termWords(need, true)).toBe('not recorded, needs 30');
		expect(termWords({ ...need, have: 0 }, false)).toBe('0 of 30');
		expect(termWords({ ...need, have: 88, want: null }, true)).toBe('88');
	});
});

describe('the room of a row', () => {
	it('is there before a second fit comes, and grows only for a sentence that needs it', () => {
		const lead = tested(1, 'activated', { curve: ending(55, 60, 33) });
		expect(rowHeight([lead])).toBe(196);
		expect(rowHeight([lead, fit(2)])).toBe(196);
		expect(rowHeight([fit(1, { tested_on: { whole: 0, part: 21 } })])).toBe(196);
		const long = tested(2, 'kept', { curve: steps(15, []), tested_on: { whole: 0, part: 24 } });
		expect(rowHeight([lead, long])).toBe(214);
		expect(rowHeight([without(lead, 'curve')])).toBe(176);
	});
});

describe('the help beside the headings', () => {
	it('speaks of bars, or of a list and lessons that can be checked, as the point has them', () => {
		const judge = helpOf(PROGRESS_POINTS.turn_judge().fits);
		expect(judge.time).toMatch(/^Both bars/);
		expect(judge.curve).toContain('Over time counts');
		expect(judge.preview).toContain('hard or partial cases');
		const lessons = helpOf(PROGRESS_POINTS.lesson_supply().fits);
		expect(lessons.preview).toContain('lessons that can be checked');
		for (const text of Object.values(lessons))
			expect(text).not.toMatch(/bars|hard or partial|sessions or tasks|Over time counts/);
	});

	it('names the table under Fits only where there is one', () => {
		expect(helpOf([]).part).not.toContain('Fits');
		expect(helpOf([fit(1)]).part).toContain('in the table under Fits');
	});

	it('says what the column shows where the most of any answer was not recorded', () => {
		const words = /more common answer of its training cases/;
		expect(helpOf([tested(1, 'kept', { curve: steps(17, [8, 8, 8]) })]).same).toMatch(words);
		expect(helpOf(PROGRESS_POINTS.lesson_supply().fits).same).not.toMatch(words);
	});
});

describe('the made-up points', () => {
	it('say of cases and models at the top of the page what their Learning tab shows', () => {
		for (const point of Object.values(PROGRESS_POINTS).map((of) => of())) {
			const cases = (point.training ?? []).length;
			if (cases > 0) expect(point.why, point.point).not.toMatch(/No proven case/);
			if ((point.learned?.machines ?? []).length === 0)
				expect(point.why, point.point).not.toMatch(/A fitted model answers/);
			expect(point.learning.selected, point.point).toBe(point.learned?.selected.length);
		}
	});
});
