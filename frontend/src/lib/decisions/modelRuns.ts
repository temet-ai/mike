import type { ModelRun, ModelScore, QuestionScore, ScoredSet } from '$lib/api/decisions';
import { capital, formatCount } from './format';

export const SETS: readonly { value: ScoredSet; label: string }[] = [
	{ value: 'test', label: 'outcomes' },
	{ value: 'labelled', label: 'labelled cases' }
];

export function setWord(set: ScoredSet): string {
	return SETS.find((s) => s.value === set)?.label ?? set;
}

/** The small model that answers is named `reader-…`. The larger one, which teaches it, is listed beside it. */
const answers = (run: ModelRun) => run.name?.startsWith('reader') ?? false;

/** The training that made the model that answers. The runs come newest first. */
export function inUse(runs: readonly ModelRun[]): ModelRun | null {
	const live = runs.filter((run) => run.went === 'live');
	return live.find(answers) ?? live[0] ?? null;
}

export interface Totals {
	cases: number;
	after: number;
	before: number | null;
	always: number;
}

const sum = (scores: readonly ModelScore[], of: keyof ModelScore) =>
	scores.reduce((total, score) => total + score[of], 0);

/**
 * Outcomes and labelled cases together. The model
 * before counts only when it was asked the same cases.
 */
export function totalsOf({ scores }: ModelRun): Totals | null {
	const pick = (who: 'before' | 'after') =>
		SETS.flatMap(({ value }) => scores[`${who}_${value}`] ?? []);
	const [before, after] = [pick('before'), pick('after')];
	const cases = sum(after, 'cases');
	if (cases === 0) return null;
	return {
		cases,
		after: sum(after, 'right'),
		before: sum(before, 'cases') === cases ? sum(before, 'right') : null,
		always: sum(after, 'always_the_same')
	};
}

/** How many more a question got right after the training. Null when either score is missing. */
export function gainOf({ before, after }: Pick<QuestionScore, 'before' | 'after'>): number | null {
	return before === undefined || after === undefined ? null : after - before;
}

/** How many scores moved each way. Null when no question has both a score before and one after. */
export function changesOf(
	questions: readonly QuestionScore[]
): { better: number; worse: number } | null {
	const gains = questions.map(gainOf).filter((gain) => gain !== null);
	if (gains.length === 0) return null;
	return {
		better: gains.filter((gain) => gain > 0).length,
		worse: gains.filter((gain) => gain < 0).length
	};
}

/**
 * The cases of a training: the new ones when it says how many are new, or else all it learned from.
 * The note is the line under the figure.
 */
export function examplesOf({ examples }: ModelRun): { count: number | null; note: string | null } {
	const { outcomes, labels, taught } = examples;
	const used = outcomes === undefined || labels === undefined ? null : outcomes + labels;
	if (examples.new !== undefined)
		return {
			count: examples.new,
			note: used === null ? 'new' : `new, of ${formatCount(used)} used`
		};
	return {
		count: used,
		note: taught === undefined ? null : `and ${formatCount(taught)} from the larger model`
	};
}

/** Why a training ended as it did, or null when there is nothing to add to its result. */
export function reasonOf(run: ModelRun): string | null {
	// A failure is copied from the log of the training, whose lines start with the time.
	const why = (run.why ?? '').replace(/^\d{2}:\d{2}:\d{2} /, '');
	// "Training failed" says no more than the word above it.
	// A model's name keeps its small letter.
	if (why !== '' && why !== 'training failed')
		return /^(mike|reader)-/.test(why) ? why : capital(why);
	return run.went === 'failed' ? 'No reason was recorded.' : null;
}

export interface ScoreGroup {
	key: 'worse' | 'better' | 'same' | 'unknown';
	label: string;
	rows: QuestionScore[];
}

const kindOf = (gain: number | null): ScoreGroup['key'] => {
	if (gain === null) return 'unknown';
	if (gain === 0) return 'same';
	return gain < 0 ? 'worse' : 'better';
};

/** The questions that got worse first, and in each group the largest change first. */
export function scoreGroups(questions: readonly QuestionScore[]): ScoreGroup[] {
	const groups: ScoreGroup[] = [
		{ key: 'worse', label: 'Got worse', rows: [] },
		{ key: 'better', label: 'Got better', rows: [] },
		{ key: 'same', label: 'No change', rows: [] },
		{ key: 'unknown', label: 'Not compared', rows: [] }
	];
	for (const row of questions)
		groups.find((group) => group.key === kindOf(gainOf(row)))?.rows.push(row);
	const size = (row: QuestionScore) => Math.abs(gainOf(row) ?? 0);
	for (const group of groups)
		group.rows.sort(
			(a, b) =>
				size(b) - size(a) || a.question.localeCompare(b.question) || a.set.localeCompare(b.set)
		);
	return groups.filter((group) => group.rows.length > 0);
}

/** "turn_judge/reaction" as its point and the question inside it. */
export function splitQuestion(question: string): { point: string; axis: string } {
	const [point = '', ...rest] = question.split('/');
	return { point, axis: rest.join('/') };
}

export interface PointQuestionRuns {
	key: string;
	axis: string;
	set: ScoredSet;
	runs: { run: ModelRun; score: QuestionScore }[];
}

/** The scores of one point: a group for each question and kind of case, with its trainings newest first. */
export function pointRuns(runs: readonly ModelRun[], point: string): PointQuestionRuns[] {
	const groups = new Map<string, PointQuestionRuns>();
	for (const run of runs)
		for (const score of run.questions) {
			const { point: of, axis } = splitQuestion(score.question);
			if (of !== point) continue;
			const key = `${axis}/${score.set}`;
			const group = groups.get(key) ?? { key, axis, set: score.set, runs: [] };
			group.runs.push({ run, score });
			groups.set(key, group);
		}
	const order = (set: ScoredSet) => SETS.findIndex((s) => s.value === set);
	return [...groups.values()].sort(
		(a, b) => a.axis.localeCompare(b.axis) || order(a.set) - order(b.set)
	);
}

/** Seconds from start to finish, or null when the start is not known. */
export function secondsOf(run: ModelRun): number | null {
	if (run.started_at === null) return null;
	const seconds = (Date.parse(run.finished_at) - Date.parse(run.started_at)) / 1000;
	return Number.isFinite(seconds) && seconds >= 0 ? seconds : null;
}
