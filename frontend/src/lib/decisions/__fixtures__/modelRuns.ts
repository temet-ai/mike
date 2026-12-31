import type { ModelRun, ModelScore, QuestionScore, ScoredSet } from '$lib/api/decisions';

/** The question, its cases, always the same, and the score before. */
type Row = [question: string, cases: number, always: number, before: number];

const OUTCOMES: Row[] = [
	['thread_status/status', 93, 88, 90],
	['turn_judge/reaction', 42, 24, 31],
	['turn_judge/finished', 38, 21, 29],
	['lesson_supply/helps', 36, 20, 22],
	['correction_classifier/corrects', 27, 15, 19],
	['thread_pick/thread', 24, 9, 17],
	['mail_reply_link/message', 18, 6, 13],
	['change_author/session', 12, 7, 9]
];
const LABELLED: Row[] = [
	['supply_verdict/used', 64, 37, 49],
	['turn_judge/reaction', 58, 31, 44],
	['search_grade/grade', 47, 19, 33],
	['semantic_tag/kind', 40, 14, 25],
	['lesson_relation/relation', 33, 17, 24],
	['skill_trigger/skill', 29, 22, 23],
	['directive/allows', 26, 18, 21],
	['topic_merge/same', 21, 13, 16]
];

const scored = (set: ScoredSet, rows: Row[], gains: number[]): QuestionScore[] =>
	rows.map(([question, cases, always_the_same, before], i) => ({
		set,
		question,
		cases,
		always_the_same,
		before,
		after: Math.min(cases, before + (gains[i] ?? 0))
	}));

const total = (rows: QuestionScore[], set: ScoredSet, who: 'before' | 'after'): ModelScore => {
	const of = rows.filter((row) => row.set === set);
	const sum = (value: (row: QuestionScore) => number) => of.reduce((n, row) => n + value(row), 0);
	return {
		right: sum((row) => row[who] ?? 0),
		cases: sum((row) => row.cases),
		always_the_same: sum((row) => row.always_the_same)
	};
};

function run(
	id: number,
	day: number,
	minutes: number,
	went: ModelRun['went'],
	examples: ModelRun['examples'],
	gains: [number[], number[]] | null,
	why: string | null = null
): ModelRun {
	const start = Date.parse(`2026-12-${day}T20:05:00Z`);
	const questions =
		gains === null
			? []
			: [...scored('test', OUTCOMES, gains[0]), ...scored('labelled', LABELLED, gains[1])];
	return {
		id,
		name: went === 'failed' ? null : `mike-decisions-202612${day}`,
		went,
		why,
		examples,
		scores:
			gains === null
				? {}
				: {
						before_test: total(questions, 'test', 'before'),
						after_test: total(questions, 'test', 'after'),
						before_labelled: total(questions, 'labelled', 'before'),
						after_labelled: total(questions, 'labelled', 'after')
					},
		questions,
		started_at: new Date(start).toISOString(),
		finished_at: new Date(start + minutes * 60_000).toISOString(),
		machine: 'mac'
	};
}

export const failedRunFixture = (): ModelRun =>
	run(
		3,
		23,
		37,
		'failed',
		{ new: 118, outcomes: 903, labels: 697, questions: 81 },
		null,
		'mike-decisions-20261223 could not be put live'
	);

/** A training of the small model that answers. Its record has no score of the model before it. */
export const smallRunFixture = (): ModelRun => {
	const like = run(
		7,
		26,
		66,
		'live',
		{ outcomes: 11000, labels: 9800, taught: 3000, questions: 53 },
		[
			[1, 4, -2, 5, 3, 2, 0, 1],
			[6, 5, 4, 7, 0, -1, 2, 1]
		]
	);
	const { after_test, after_labelled } = like.scores;
	return {
		...like,
		name: 'reader-202612262005',
		scores: { after_test, after_labelled },
		questions: like.questions.map(({ before: _, ...score }) => score)
	};
};

/** Six trainings, newest first: five put a model in use, one failed. */
export const modelRunsFixture = (): ModelRun[] => [
	run(6, 25, 134, 'live', { new: 164, outcomes: 921, labels: 679, questions: 85 }, [
		[1, 4, -2, 5, 3, 2, 0, 1],
		[6, 5, 4, 7, 0, -1, 2, 1]
	]),
	run(5, 24, 129, 'live', { new: 92, outcomes: 911, labels: 689, questions: 84 }, [
		[0, -3, 1, 0, -2, 1, 0, 0],
		[-2, 1, 0, 2, 0, -1, 0, 0]
	]),
	failedRunFixture(),
	run(2, 22, 141, 'live', { new: 203, outcomes: 894, labels: 706, questions: 81 }, [
		[0, 2, 3, 1, 0, 1, 2, -1],
		[3, 2, 0, 4, 1, 0, 0, 1]
	]),
	run(1, 21, 126, 'live', { new: 71, outcomes: 880, labels: 720, questions: 80 }, [
		[-1, 0, 0, 1, 0, 0, -1, 0],
		[0, 1, -2, 0, 0, 0, 1, 0]
	]),
	run(0, 20, 418, 'live', { new: 7047, outcomes: 2332, labels: 4795, questions: 85 }, [
		[2, 6, 4, 7, 3, 4, 2, 0],
		[9, 7, 8, 10, 4, 1, 3, 2]
	])
];
