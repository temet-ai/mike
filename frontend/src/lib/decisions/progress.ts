import type {
	CurveStep,
	Fit,
	PointDetail,
	Requirement,
	SelectedModel,
	Share,
	TestedOn
} from '$lib/api/decisions';
import { rateTier, wholePercent } from '$lib/components/ui/rate-cell/rate';
import { parseIso } from '$lib/time';
import { formatCount, formatDay, formatMoment } from './format';
import { byPhase, isMet, rowKey } from './learning';
import { counted } from './words';

/** The most fits the server sends of one question, and of one point. */
const MOST_OF_QUESTION = 20;
const MOST_OF_POINT = 200;

/**
 * What a fit led to. A candidate made a model that is tried beside real prompts and answers nothing yet. A
 * preview made none, so it never has the colour or the words of one.
 */
export type FitResult = 'chosen' | 'candidate' | 'not_chosen' | 'preview';

type Outcome = Pick<Fit, 'decision' | 'unusable'>;

/** Whether the model a fit made is damaged, or rests on something that is left out since. */
const isUnusable = ({ decision, unusable }: Outcome) =>
	decision !== 'insufficient' && typeof unusable === 'string';

export function resultOf(fit: Outcome): FitResult {
	if (fit.decision === 'insufficient') return 'preview';
	if (isUnusable(fit)) return 'not_chosen';
	if (fit.decision === 'activated') return 'chosen';
	return fit.decision === 'candidate' ? 'candidate' : 'not_chosen';
}

const RESULTS: Record<Fit['decision'], string> = {
	activated: 'Chosen',
	candidate: 'On trial',
	kept: 'Not chosen',
	insufficient: 'Too few cases'
};

/** The result in words. A result this page does not know is written as sent. */
export function fitResult(fit: Outcome): string {
	if (isUnusable(fit)) return `Can't be used${fit.unusable ? `: ${fit.unusable}` : ''}`;
	return RESULTS[fit.decision] ?? fit.decision;
}

/** What became of the model of a chosen fit, when it is no longer the one chosen for its question. */
export function laterFate(
	fit: Fit,
	selected: readonly SelectedModel[] | undefined
): 'later replaced' | 'taken out of use' | null {
	if (resultOf(fit) !== 'chosen' || selected === undefined || fit.artifact_id === null) return null;
	const now = selected.filter((model) => model.variant === fit.variant && model.axis === fit.axis);
	if (now.some((model) => model.model === fit.artifact_id)) return null;
	return now.length > 0 ? 'later replaced' : 'taken out of use';
}

/** What stands beside a result: what became of a chosen model since, or that one on trial answers nothing yet. */
export const resultNote = (fit: Fit, selected: readonly SelectedModel[] | undefined) =>
	resultOf(fit) === 'candidate' ? 'answers nothing yet' : laterFate(fit, selected);

// What a fit was tested on

export type TestKind = 'whole' | 'mixed' | 'part' | 'lessons' | 'unknown';

export interface Tested extends TestedOn {
	kind: TestKind;
}

const measured = (step: CurveStep): step is CurveStep & { right: number; tested: number } =>
	typeof step.right === 'number' && typeof step.tested === 'number' && step.tested > 0;

export const measuredSteps = (steps: readonly CurveStep[]) => steps.filter(measured);

/** A lesson fit says in its fields that every case stands for the point. They are only the lessons that can be checked. */
export const isLessonFit = (fit: Pick<Fit, 'key' | 'id'>) => rowKey(fit).startsWith('lessons:');

export function testedOf(fit: Pick<Fit, 'key' | 'id' | 'curve' | 'tested_on'>): Tested {
	const last = measuredSteps(fit.curve ?? []).at(-1);
	const byCurve =
		last && typeof last.tested_whole === 'number'
			? { whole: last.tested_whole, part: Math.max(0, last.tested - last.tested_whole) }
			: null;
	const { whole, part } = fit.tested_on ?? byCurve ?? { whole: 0, part: 0 };
	if (isLessonFit(fit)) return { kind: 'lessons', whole, part };
	if (whole + part === 0) return { kind: 'unknown', whole, part };
	if (part === 0) return { kind: 'whole', whole, part };
	return { kind: whole === 0 ? 'part' : 'mixed', whole, part };
}

const standing = (n: number) =>
	counted(n, 'case that stands', 'cases that stand') + ' for the point';

export function testKindWords({ kind, whole, part }: Tested): string {
	if (kind === 'whole') return standing(whole);
	if (kind === 'mixed') return `A mix: ${standing(whole)}, ${formatCount(part)} hard or partial`;
	if (kind === 'part') return 'Hard or partial cases only';
	return kind === 'lessons'
		? 'Only lessons that can be checked'
		: 'Kind of test cases not recorded';
}

/** The same under the number of test cases in the table of fits, a line for each kind. */
export function testKindNotes({ kind, whole, part }: Tested): string[] {
	if (kind === 'whole') return ['for the point'];
	if (kind === 'mixed')
		return [`${formatCount(whole)} for the point`, `${formatCount(part)} hard or partial`];
	if (kind === 'part') return ['all hard or partial'];
	return kind === 'lessons' ? ['lessons that can be checked'] : [];
}

export function testSizeWords(kind: TestKind, groups: number | null | undefined): string | null {
	if (groups === null || groups === undefined) return null;
	const size =
		kind === 'lessons'
			? counted(groups, 'separate session family', 'separate session families')
			: counted(groups, 'separate session or task', 'separate sessions or tasks');
	return `${size} in the test`;
}

/** How many cases a fit was tested on. */
export function testCases(fit: Fit): number | null | undefined {
	const tested = measuredSteps(fit.curve ?? []).at(-1)?.tested;
	if (tested !== undefined) return tested;
	return fit.tested_on ? fit.tested_on.whole + fit.tested_on.part : fit.test;
}

// The curve

/** Only a test on enough cases that all stand for the point gives a share that may be printed as one of the point. */
export const mayPrintShare = (kind: TestKind, tested: number) =>
	kind === 'whole' && !['none', 'few'].includes(rateTier(tested));

/**
 * What a step has of always giving one same answer: the most that any answer gets right that way. Where
 * the fit did not record it, what the answer more common in the training of the step gets.
 */
export const fixedAnswer = (step: CurveStep): number | null =>
	step.best_fixed ?? step.right_if_same ?? null;

export interface Bar {
	right: number;
	/** False when another fixed answer may get more than this one. */
	highest: boolean;
}

/** What a model has to beat to have learned something. Every step has the same test, so the highest figure counts. */
export function barToBeat(steps: readonly CurveStep[]): Bar | null {
	const known = steps
		.flatMap(({ best_fixed: best, right_if_same: same }) => [best, same])
		.filter((figure) => typeof figure === 'number');
	if (known.length === 0) return null;
	const right = Math.max(...known);
	const tested = measuredSteps(steps).at(-1)?.tested ?? 0;
	// Each case has one right answer, so no other answer gets more than the cases this one gets wrong.
	const highest =
		steps.some((step) => typeof step.best_fixed === 'number') || right >= tested - right;
	return { right, highest };
}

/** The chance to get at least this many right by luck, when every case is right as often as the bar has it. */
export function chanceOf(right: number, tested: number, bar: number): number {
	if (right <= 0 || bar >= tested) return 1;
	if (bar <= 0 || right > tested) return 0;
	const odds = Math.log(bar) - Math.log(tested - bar);
	// In logarithms, because the first terms of a large test are too small for a number.
	let term = tested * Math.log1p(-bar / tested);
	let sum = 0;
	for (let hits = 0; hits <= tested; hits += 1) {
		if (hits >= right) sum += Math.exp(term);
		term += Math.log(tested - hits) - Math.log(hits + 1) + odds;
	}
	return Math.min(1, sum);
}

/** From this chance on, a lead can be luck. */
const LUCK = 0.05;

/**
 * How the last measured step stands to the bar. Only `clear` may look or read as if something was
 * learned. `unknown`: no bar at all. `open`: above a bar that may not be the highest. `level`: not
 * above it. `close`: above it by no more than luck can give, or on too few cases.
 */
export type Lead = 'unknown' | 'open' | 'level' | 'close' | 'clear';

export function leadOf(steps: readonly CurveStep[]): Lead {
	const last = measuredSteps(steps).at(-1);
	const bar = barToBeat(steps);
	if (last === undefined || bar === null) return 'unknown';
	if (last.right <= bar.right) return 'level';
	if (!bar.highest) return 'open';
	const few = rateTier(last.tested) === 'few';
	return few || chanceOf(last.right, last.tested, bar.right) >= LUCK ? 'close' : 'clear';
}

const RIGHT: Record<TestKind, string> = {
	whole: 'right',
	lessons: 'right',
	unknown: 'right',
	mixed: 'right on a mix of cases',
	part: 'hard or partial cases right'
};

const NOT_SHOWN = 'so this does not show whether anything was learned.';
const ENDINGS: Record<Exclude<Lead, 'unknown'>, string> = {
	open: `, ${NOT_SHOWN}`,
	level: ', so nothing is learned yet.',
	close: '. That is too close to tell.',
	clear: '.'
};

/** What the last step got right, and whether that shows any learning. Null when no step was measured. */
export function curveSentence(steps: readonly CurveStep[], kind: TestKind): string | null {
	const last = measuredSteps(steps).at(-1);
	if (last === undefined) return null;
	const of = (n: number) => `${formatCount(n)} of ${formatCount(last.tested)}`;
	const right = `${of(last.right)} ${RIGHT[kind]}.`;
	const [bar, lead] = [barToBeat(steps), leadOf(steps)];
	if (bar === null || lead === 'unknown')
		return `${right} There is no figure for always giving the same answer, ${NOT_SHOWN}`;
	const most = bar.highest ? `up to ${of(bar.right)}` : `${of(bar.right)} or more`;
	return `${right} Always giving the same answer gets ${most}${ENDINGS[lead]}`;
}

/** Why steps could not be measured, one line for each reason: "25%, 50%: …". */
export function unmeasuredReasons(steps: readonly CurveStep[]): { of: string; why: string }[] {
	const reasons = new Map<string, number[]>();
	for (const step of steps)
		if (!measured(step) && step.why)
			reasons.set(step.why, [...(reasons.get(step.why) ?? []), step.percent]);
	return [...reasons].map(([why, percents]) => ({
		of: percents.map((percent) => `${percent}%`).join(', '),
		why
	}));
}

// Figures of a fit

/** A share in percent with its cases, or its cases alone when they are too few for a percentage. */
export function shareWords({ right, total }: Share): { main: string; cases: string | null } {
	const cases = `${formatCount(right)} of ${formatCount(total)}`;
	return rateTier(total) === 'few'
		? { main: cases, cases: null }
		: { main: `${wholePercent(right, total)}%`, cases };
}

/** Both answers to the same newer cases. Null when there was nothing to compare. */
export function comparison(
	fit: Pick<Fit, 'before' | 'after'>
): { before: Share; after: Share } | null {
	const { before, after } = fit;
	return before?.total && after?.total ? { before, after } : null;
}

/** How a fit stands in the bars over time. `past`: it was chosen, and no longer is. */
export type BarKind = 'chosen' | 'past' | 'not_chosen' | 'few' | 'none';

export function barKind(fit: Fit, selected: readonly SelectedModel[] | undefined): BarKind {
	const result = resultOf(fit);
	if (result === 'preview') return 'few';
	if (comparison(fit) === null) return 'none';
	if (result !== 'chosen') return 'not_chosen';
	return laterFate(fit, selected) === null ? 'chosen' : 'past';
}

/** "20 December, chosen, later replaced. Before 49 of 60, after 55 of 60." */
export function fitName(fit: Fit, selected?: readonly SelectedModel[]): string {
	const at = parseIso(fit.at);
	const day =
		at === null
			? ''
			: `${new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'long' }).format(at)}, `;
	const both = resultOf(fit) === 'preview' ? null : comparison(fit);
	const of = (share: Share) => `${formatCount(share.right)} of ${formatCount(share.total)}`;
	const figures = both ? ` Before ${of(both.before)}, after ${of(both.after)}.` : '';
	const result = fitResult(fit);
	const note = resultNote(fit, selected);
	return `${day}${result.charAt(0).toLowerCase()}${result.slice(1)}${note ? `, ${note}` : ''}.${figures}`;
}

/** Test cases that stand for the point and are in neither share, because one of the two had no answer. */
export function uncompared(fit: Fit): number {
	const both = comparison(fit);
	if (!both || isLessonFit(fit)) return 0;
	return Math.max(0, (fit.tested_on?.whole ?? 0) - both.before.total);
}

/** "4 fits since 20 Dec". The server sends no more than 20 of a question, so that many need not be all. */
export function fitsSince(fits: readonly Fit[], now?: number): string {
	const since = formatDay(fits[0]?.at, now);
	return fits.length === MOST_OF_QUESTION
		? `${MOST_OF_QUESTION} newest fits since ${since}`
		: `${fits.length} fits since ${since}`;
}

/** Which fits the list leaves out. Null when it has every one. */
export function fitsLeftOut(fits: readonly Fit[]): string | null {
	if (fits.length >= MOST_OF_POINT) return `The ${MOST_OF_POINT} newest fits of this point.`;
	const count = new Map<string, number>();
	for (const fit of fits) count.set(questionKey(fit), (count.get(questionKey(fit)) ?? 0) + 1);
	return Math.max(0, ...count.values()) >= MOST_OF_QUESTION
		? `The ${MOST_OF_QUESTION} newest fits of each question.`
		: null;
}

// Questions and their groups

export type ProgressGroup = 'tested' | 'few' | 'none';

export interface ProgressQuestion {
	/** Its version and its name. */
	key: string;
	variant: string;
	axis: string;
	group: ProgressGroup;
	/** Oldest first. */
	fits: Fit[];
	/** The terms counted at its newest fit, or those of a first one. */
	needs: Requirement[];
	/** Cases it can learn from. Null when this mike does not say. */
	cases: number | null;
}

const questionKey = ({ variant, axis }: { variant: string; axis: string }) => `${variant}/${axis}`;

function groupOfFits(fits: readonly Fit[]): ProgressGroup {
	if (fits.length === 0) return 'none';
	return fits.every((fit) => fit.decision === 'insufficient') ? 'few' : 'tested';
}

/** Cases to learn from, of one question or of the whole point. Null when this mike does not say. */
export function casesOf(
	{ training }: Pick<PointDetail, 'training'>,
	role: 'fit' | 'test_only',
	question?: string
): number | null {
	if (training === undefined) return null;
	return training
		.filter((row) => row.role === role && (question ?? questionKey(row)) === questionKey(row))
		.reduce((sum, row) => sum + row.examples, 0);
}

/** Every question that has a fit or the terms of one, in the order of the examples. */
export function questionsOf(point: PointDetail): ProgressQuestion[] {
	/** A mike from before this list sent another shape under the same name. */
	const needs = (point.needs ?? []).filter((need) => need.what !== undefined);
	const fits = [...(point.fits ?? [])].sort(
		(a, b) => Date.parse(a.at) - Date.parse(b.at) || a.id - b.id
	);
	const names = new Map([...needs, ...fits].map((row) => [questionKey(row), row]));
	return [...names]
		.map(([key, { variant, axis }]) => {
			const own = fits.filter((fit) => questionKey(fit) === key);
			const newest = own.at(-1)?.requirements ?? [];
			return {
				key,
				variant,
				axis,
				group: groupOfFits(own),
				fits: own,
				needs: byPhase(
					newest.length > 0 ? newest : needs.filter((need) => questionKey(need) === key)
				),
				cases: casesOf(point, 'fit', key)
			};
		})
		.sort((a, b) => a.key.localeCompare(b.key));
}

/**
 * The questions as they stood when the tab was opened, with the numbers of now. One that would now
 * stand in another group keeps its old numbers with its old place, so that the two still agree.
 */
export function settled(
	opened: readonly ProgressQuestion[],
	now: readonly ProgressQuestion[]
): ProgressQuestion[] {
	const known = new Set(opened.map((question) => question.key));
	return [
		...opened.map(
			(old) =>
				now.find((question) => question.key === old.key && question.group === old.group) ?? old
		),
		...now.filter((question) => !known.has(question.key))
	];
}

/** The newest fit that was tested, or the newest of all when none was. */
export function firstChoice(fits: readonly Fit[]): Fit | undefined {
	return fits.findLast((fit) => resultOf(fit) !== 'preview') ?? fits.at(-1);
}

export const hasCurve = (fit: Fit | undefined) => (fit?.curve ?? []).length > 0;

/** Lesson models are never compared with what mike answers now, so their fits stand in a list and not in bars. */
export const hasBars = (fits: readonly Fit[]) => fits.some((fit) => !isLessonFit(fit));

const WIDTHS: readonly number[] = [120, 120, 170, 238, 306];
const WIDEST = 320;

/** One width of the second column for all questions of a group, so that their charts line up. */
export function secondColumn(questions: readonly ProgressQuestion[]): number {
	if (questions.some(({ fits }) => !hasBars(fits))) return WIDEST;
	return WIDTHS[Math.max(0, ...questions.map(({ fits }) => fits.length))] ?? WIDEST;
}

const LIST_ROWS = 5;

/** The newest fits for the list, newest first, always with the ones in `keep`. */
export function listed(fits: readonly Fit[], keep: readonly string[]): Fit[] {
	const from = fits.length - LIST_ROWS;
	return fits.filter((fit, at) => at >= from || keep.includes(rowKey(fit))).reverse();
}

// What a fit needs

/** The three terms that are furthest from met, in the order given, and how many are left out. */
export function shortestTerms(
	needs: readonly Requirement[],
	most = 3
): { shown: Requirement[]; more: number } {
	const reached = ({ have, want }: Requirement) =>
		typeof want === 'number' && want > 0 ? (have ?? 0) / want : 1;
	const worst = new Set(
		[...needs]
			.sort((a, b) => Number(isMet(a)) - Number(isMet(b)) || reached(a) - reached(b))
			.filter((_, at) => at < most)
	);
	return { shown: needs.filter((need) => worst.has(need)), more: needs.length - worst.size };
}

/** Questions without a fit, those with equal terms together. */
export function sharedTerms(questions: readonly ProgressQuestion[]): ProgressQuestion[][] {
	const rows = new Map<string, ProgressQuestion[]>();
	for (const question of questions) {
		const terms = question.needs.map(({ phase, what, have, want }) => [phase, what, have, want]);
		const key = JSON.stringify(terms);
		rows.set(key, [...(rows.get(key) ?? []), question]);
	}
	return [...rows.values()];
}

/** The figures of a term: "14 of 20", "needs 20". */
export function termWords({ have, want }: Requirement, fitted: boolean): string {
	const known = have !== null && have !== undefined;
	if (want === null || want === undefined) return known ? formatCount(have) : 'not recorded';
	if (known) return `${formatCount(have)} of ${formatCount(want)}`;
	return `${fitted ? 'not recorded, ' : ''}needs ${formatCount(want)}`;
}

/** "26 Dec 18:50 too few cases", when the newest fit is not the one shown. */
export function newerPreview(fits: readonly Fit[], shown: Fit): string | null {
	const newest = fits.at(-1);
	if (!newest || newest === shown || newest.decision !== 'insufficient') return null;
	return resultOf(shown) === 'preview' ? null : `${formatMoment(newest.at)} too few cases`;
}

// Room

/** As many letters as the sentence under a curve can have on two lines of its narrowest place. */
const TWO_LINES = 140;

/**
 * How high a row of tested fits is from the start, so that neither choosing another fit nor a new one
 * that comes with a refresh moves what stands under it.
 */
export function rowHeight(fits: readonly Fit[]): number {
	if (fits.every((fit) => fit.curve === undefined)) return 176;
	return Math.max(
		...fits.map((fit) => {
			const steps = fit.curve ?? [];
			const sentence = curveSentence(steps, testedOf(fit).kind);
			const height = (sentence?.length ?? 0) > TWO_LINES ? 214 : 196;
			// The preview heading and the explanation of a missing step together
			// make the numbers taller than the plot. Reserve the extra line up front.
			if (!sentence || resultOf(fit) !== 'preview') return height;
			return height + 18 * unmeasuredReasons(steps).length;
		})
	);
}
