import type {
	CurveStep,
	Fit,
	FitPhase,
	PointDetail,
	Requirement,
	SelectedModel,
	Share,
	TestedOn,
	TrainingSource
} from '$lib/api/decisions';
import { detailFixture, NOW, without } from './points';

/** Every figure here is made up. */

const HOUR = 3_600_000;
const at = (daysAgo: number, hours = 0) =>
	new Date(NOW - daysAgo * 24 * HOUR - hours * HOUR).toISOString();
const share = (right: number, total: number): Share => ({ right, total });

type Row = [
	percent: number,
	groups: number,
	cases: number,
	right: number | null,
	same?: number | null,
	loss?: number | null
];

const TOO_FEW = 'nothing can be learned from so few cases';

/**
 * The steps of one curve. Every step has the same test, and so the same most that one fixed answer gets:
 * the highest `same` unless it is given.
 */
export function curveOf(
	rows: Row[],
	tested: number,
	whole: number,
	groups: number,
	fixed: number | null = Math.max(-1, ...rows.map(([, , , , same]) => same ?? -1))
): CurveStep[] {
	const best = fixed === -1 ? null : fixed;
	return rows.map(([percent, sessions, cases, right, same = null, loss = null]) => ({
		percent,
		groups: sessions,
		cases,
		right,
		tested: right === null ? null : tested,
		tested_groups: right === null ? null : groups,
		tested_whole: right === null ? null : whole,
		right_if_same: right === null ? null : same,
		best_fixed: right === null ? null : best,
		log_loss: right === null ? null : loss,
		why: right === null ? TOO_FEW : null
	}));
}

let made = 0;

export function fitOf(
	question: { variant: string; axis: string },
	when: string,
	change: Partial<Fit> = {}
): Fit {
	made += 1;
	const compared = change.before?.total ?? 0;
	return {
		key: `run:${question.variant}:${question.axis}:${when}`,
		id: made,
		...question,
		at: when,
		manifest: 'c41d'.repeat(16),
		decision: 'insufficient',
		reason: '18 more separate sessions or tasks in the newest weeks',
		before: null,
		after: null,
		gain_low: null,
		gain_high: null,
		gain: null,
		certainty: null,
		train: 31,
		calibration: 12,
		test: compared,
		reserved: 0,
		curve: [],
		tested_on: null,
		requirements: needsOf(question, 8, 11, 6),
		windows: { from: at(40), calibration_from: at(12), test_from: at(8), to: when },
		counts: { true: 21, false: 64 },
		metrics: {},
		policy: { groups: 30, per_answer: 20 },
		artifact_id: null,
		compared_with: null,
		code_version: 'fit-4',
		...change
	};
}

export function needsOf(
	question: { variant: string; axis: string },
	train: number | null,
	calibration: number | null,
	test: number | null
): Requirement[] {
	const need = (phase: FitPhase, what: string, have: number | null, want: number) => ({
		...question,
		phase,
		what,
		have,
		want,
		proof: null
	});
	return [
		need('test', 'separate sessions or tasks', test, 30),
		need('train', 'cases with the second most common answer', train, 20),
		need('calibration', 'cases', calibration, 20)
	];
}

/** Before and after of a tested fit, with the interval a fit of that size could have. */
function compared(before: number, after: number, total: number, model: number, certainty = 0.95) {
	const gain = (after - before) / total;
	return {
		before: share(before, total),
		after: share(after, total),
		gain,
		gain_low: gain - 0.08,
		gain_high: gain + 0.09,
		certainty,
		artifact_id: model,
		requirements: []
	};
}
const chosen = (before: number, after: number, total: number, model: number): Partial<Fit> => ({
	decision: 'activated',
	reason: `Right on ${after} of ${total} newer cases, before ${before}`,
	...compared(before, after, total, model)
});
const kept = (before: number, after: number, total: number, model: number): Partial<Fit> => ({
	decision: 'kept',
	reason: 'Not shown to be better by 2.0 points at 97.5% certainty',
	...compared(before, after, total, model, 0.975)
});
const testedOn = (whole: number, part: number): { tested_on: TestedOn } => ({
	tested_on: { whole, part }
});

function examplesOf(
	question: { variant: string; axis: string },
	examples: number,
	role: TrainingSource['role'] = 'fit'
): TrainingSource {
	return {
		...question,
		target: 'true',
		writer: 'operator',
		source: 'blind_check',
		observes: 'An answer given before mike showed its own.',
		role,
		examples,
		groups: Math.ceil(examples * 0.7),
		answered: examples,
		answered_right: Math.floor(examples * 0.8),
		window_answered: Math.ceil(examples * 0.2),
		window_answered_right: Math.floor(examples * 0.16),
		first_at: at(30),
		last_at: at(1)
	};
}

const SOURCES: PointDetail['sources'] = (
	[
		['blind_check', 'operator', 'fit', 'An answer given before mike showed its own.'],
		['blind_check_hard', 'operator', 'fit', 'The same, for a case mike was unsure about.'],
		['turn_receipts', 'code', 'fit', 'What the tools of the turn reported.'],
		['decision_page_review', 'unknown', 'review', 'A review written on this page.']
	] as const
).map(([source, writer, role, observes]) => ({
	axis: '*',
	source,
	version: 1,
	writer,
	role,
	observes,
	reason: role === 'fit' ? 'It settles the question.' : 'The page shows the answer first.'
}));

const modelOf = (
	question: { variant: string; axis: string },
	model: number,
	kind: SelectedModel['kind'] = 'shared'
): SelectedModel => ({
	...question,
	model,
	digest: null,
	since: at(1),
	reason: 'It was right more often on newer cases.',
	kind
});

const newestFirst = (fits: Fit[]) => [...fits].sort((a, b) => Date.parse(b.at) - Date.parse(a.at));

const ending = (text: string) => `${text.charAt(0).toUpperCase()}${text.slice(1)}.`;

/** The line under the name of a point without an answering model, as mike words it. */
function whyOf({ evidence }: PointDetail, fits: Fit[], chosen: number, examples: number): string {
	const [last] = newestFirst(fits);
	if (chosen > 0)
		return `A fitted model is chosen for ${chosen} of its questions, and no machine has loaded it yet.`;
	if (last?.decision === 'insufficient')
		return `Too few cases for a fit yet. ${ending(last.reason)}`;
	if (last?.decision === 'candidate') return `A fitted model is on trial. ${ending(last.reason)}`;
	if (last !== undefined) return `The last fitted model was not put in use. ${ending(last.reason)}`;
	if (examples > 0)
		return `${examples} examples from ${Math.ceil(examples * 0.7)} sessions or tasks, and no fit has run on them yet.`;
	return `No proven case yet. Needs: ${evidence.charAt(0).toLowerCase()}${evidence.slice(1)}.`;
}

/** The head of the page in the terms of its Learning tab: the same cases, fits and chosen models. */
function agreeing(point: PointDetail): PointDetail {
	const [training, fits] = [point.training ?? [], point.fits ?? []];
	const sum = (of: (row: TrainingSource) => number | undefined) =>
		training.reduce((total, row) => total + (of(row) ?? 0), 0);
	const chosen = point.learned?.selected.length ?? 0;
	const [last] = newestFirst(fits);
	const examples = sum((row) => row.examples);
	return {
		...point,
		...(point.state === 'inactive'
			? {}
			: { state: 'unresolved', why: whyOf(point, fits, chosen, examples) }),
		volume: { ...point.volume, by_fit: 0 },
		labels: {
			...point.labels,
			independent: {
				right: sum((row) => row.window_answered_right),
				total: sum((row) => row.window_answered)
			}
		},
		learning: {
			examples,
			groups: sum((row) => row.groups),
			last_fit_at: last?.at ?? null,
			last_fit_result: last?.decision ?? null,
			selected: chosen,
			loaded_on: 0,
			served: 0,
			last_served_at: null,
			active: 0
		}
	};
}

function pointWith(name: string, change: Partial<PointDetail>): PointDetail {
	const base = detailFixture(name);
	return agreeing({
		...base,
		sources: SOURCES,
		activations: [],
		moves: [],
		training: [],
		needs: [],
		...change,
		fits: newestFirst(change.fits ?? []),
		learned: { ...base.learned, machines: [], selected: change.learned?.selected ?? [] }
	});
}

const MAIL = { variant: 'mail_reply_link_v1', axis: 'which' };
const JUDGE = 'turn_judge_v4';
const judge = (axis: string) => ({ variant: JUDGE, axis });

/** Eight questions: every result, every kind of test, twenty fits, few cases and too few. */
function manyQuestions(): PointDetail {
	const happened = judge('check_happened');
	const reaction = judge('reaction');
	const backed = judge('backed_by_a_check');
	const shipped = judge('shipment_happened');
	const corrected = judge('corrected');
	const done = judge('done');
	const fault = judge('finds_fault');
	const delivery = judge('delivery');
	const fits = [
		fitOf(happened, at(24, 12)),
		fitOf(happened, at(17, 12), { ...kept(29, 30, 41, 2), ...testedOn(41, 0) }),
		fitOf(happened, at(10, 12), {
			...chosen(38, 44, 52, 3),
			...testedOn(52, 0),
			curve: curveOf(
				[
					[25, 41, 80, 31, 30, 0.67],
					[50, 82, 161, 38, 30, 0.55],
					[100, 164, 322, 43, 30, 0.41]
				],
				52,
				52,
				44
			)
		}),
		fitOf(happened, at(2, 12), {
			...chosen(61, 74, 82, 5),
			...testedOn(86, 0),
			certainty: 0.975,
			gain: 0.171,
			curve: curveOf(
				[
					[25, 60, 118, 55, 51, 0.63],
					[50, 121, 240, 67, 51, 0.47],
					[100, 242, 473, 76, 51, 0.31]
				],
				86,
				86,
				64
			)
		}),
		fitOf(reaction, at(15, 10), { ...kept(22, 20, 33, 6), ...testedOn(33, 0) }),
		fitOf(reaction, at(1, 10), {
			...kept(31, 33, 40, 7),
			...testedOn(40, 12),
			curve: curveOf(
				[
					[25, 22, 35, 29, 30, 0.82],
					[50, 45, 80, 35, 30, 0.69],
					[100, 91, 166, 41, 27, 0.55]
				],
				52,
				40,
				38
			)
		}),
		fitOf(reaction, at(0, 1), {
			...testedOn(0, 14),
			curve: curveOf(
				[
					[25, 9, 14, 7, 8, 0.68],
					[50, 18, 31, 9, 8, 0.61],
					[100, 36, 58, 12, 8, 0.49]
				],
				14,
				0,
				12
			)
		}),
		fitOf(backed, at(8, 9)),
		fitOf(backed, at(1, 9), {
			decision: 'kept',
			reason: 'No test case stands for the point',
			artifact_id: 8,
			...testedOn(0, 21),
			curve: curveOf(
				[
					[25, 24, 41, 9, null, 0.77],
					[50, 49, 88, 13, null, 0.66],
					[100, 98, 170, 15, null, 0.58]
				],
				21,
				0,
				17
			)
		}),
		...Array.from({ length: 20 }, (_, i) => {
			const total = 34 + 3 * i;
			const before = Math.round(total * (0.68 + (i % 3) * 0.02));
			const better = i === 6 || i === 12 || i === 19;
			const after = better ? Math.round(total * (0.82 + i * 0.005)) : before + (i % 4) - 1;
			const result = better ? chosen : kept;
			if (i < 2) return fitOf(shipped, at(20 - i, 5));
			return fitOf(shipped, at(20 - i, 5), {
				...result(before, after, total, 20 + i),
				...testedOn(total, 0),
				curve: curveOf(
					[
						[25, 14 * i, 30 * i, Math.round(total * 0.69), Math.round(total * 0.57), 0.6],
						[50, 28 * i, 61 * i, Math.round(total * 0.82), Math.round(total * 0.57), 0.41],
						[100, 56 * i, 122 * i, Math.round(total * 0.93), Math.round(total * 0.57), 0.24]
					],
					total,
					total,
					Math.round(total * 0.8)
				)
			});
		}),
		fitOf(corrected, at(3, 3), {
			...kept(5, 6, 9, 41),
			...testedOn(9, 0),
			curve: curveOf(
				[
					[25, 8, 11, 5, 5, 0.71],
					[50, 16, 24, 5, 5, 0.66],
					[100, 32, 50, 7, 5, null]
				],
				9,
				9,
				7
			)
		}),
		fitOf(done, at(5, 3), {
			...kept(25, 25, 36, 42),
			...testedOn(36, 0),
			curve: curveOf(
				[
					[25, 12, 20, 20, 25, 0.7],
					[50, 24, 41, 23, 25, 0.69],
					[100, 48, 80, 25, 11, 0.68]
				],
				36,
				36,
				30
			)
		}),
		fitOf(fault, at(0, 1), {
			...testedOn(0, 9),
			curve: curveOf(
				[
					[25, 4, 6, null],
					[50, 9, 13, 5, 5, 0.74],
					[100, 19, 27, 6, 4, 0.66]
				],
				9,
				0,
				6
			)
		}),
		fitOf(delivery, at(0, 1), { requirements: needsOf(delivery, 1, 1, 4) })
	];
	return pointWith('turn_judge', {
		fits,
		training: [happened, reaction, backed, shipped, corrected, done, fault, delivery].map(
			(question, i) => examplesOf(question, 40 + 60 * (i % 4))
		),
		learned: {
			switched_on: true,
			selected: [modelOf(happened, 5), modelOf(shipped, 39)],
			machines: [],
			here: null
		}
	});
}

const LESSONS = { variant: 'lesson_selection_v3', axis: 'applicable' };

function lessonNeeds(): Requirement[] {
	const need = (
		phase: FitPhase,
		what: string,
		have: number,
		want: number,
		proof: string | null = null
	): Requirement => ({ ...LESSONS, phase, what, have, want, proof });
	return [
		need('train', 'lessons that applied', 27, 30),
		need('train', 'lessons that did not apply', 9, 30),
		need('train', 'separate session families', 12, 15),
		need('calibration', 'sessions where a known lesson applied, to choose the limit', 4, 20),
		need('calibration', 'sessions where a new lesson applied, to choose the limit', 16, 20),
		need(
			'test',
			'sessions where a known lesson applied, to hold it back',
			2,
			30,
			'too_few_applied_families'
		),
		need(
			'test',
			'sessions where a new lesson applied, to hold it back',
			24,
			30,
			'too_few_applied_families'
		),
		need(
			'test',
			'sessions sent a known lesson by the draw, to send it unasked',
			20,
			30,
			'too_few_drawn_families'
		)
	];
}

const lessonFit = (id: number, when: string, change: Partial<Fit>): Fit =>
	fitOf(LESSONS, when, {
		key: `lessons:${id}`,
		id,
		requirements: lessonNeeds(),
		reason: 'Too few sessions where a lesson applied',
		code_version: null,
		...change
	});

/** The figures that showed why the bar is the best of all steps: nothing is learned here. */
export const NOTHING_LEARNED = curveOf(
	[
		[25, 3, 8, null],
		[50, 6, 17, 16, 16, 0.71],
		[100, 12, 35, 16, 8, 0.69]
	],
	24,
	24,
	9
);

/** A point for each state of Progress, by the name of the point that shows it. */
export const PROGRESS_POINTS = {
	/** No case at all: the terms of a first fit, where cases can come from, and the proof needed. */
	recall_topic: (): PointDetail =>
		pointWith('recall_topic', {
			needs: needsOf({ variant: '', axis: 'topic' }, 0, 0, 0),
			training: [examplesOf({ variant: 'recall_topic_v1', axis: 'topic' }, 14, 'test_only')]
		}),
	/** No case, and nothing it could learn from. */
	topic_merge: (): PointDetail => pointWith('topic_merge', { sources: [] }),
	/** Cases of one question, and no fit. */
	change_author: (): PointDetail => {
		const question = { variant: 'change_author_v2', axis: 'author' };
		return pointWith('change_author', {
			needs: needsOf(question, null, null, null),
			training: [examplesOf(question, 14)]
		});
	},
	/** Cases of nine questions and no fit: seven with the same terms, two with others. */
	supply_verdict: (): PointDetail => {
		const names = ['followed', 'read', 'relevant', 'late', 'repeated', 'wrong_place', 'ignored'];
		const same = names.map((axis) => ({ variant: 'supply_verdict_program_v1', axis }));
		const other = ['helped', 'harmed'].map((axis) => ({ variant: 'supply_verdict_v2', axis }));
		return pointWith('supply_verdict', {
			needs: [
				...same.flatMap((question) => needsOf(question, null, null, null)),
				...other.flatMap((question) =>
					needsOf(question, null, null, null).map((need) => ({ ...need, want: 40 }))
				)
			],
			training: [...same, ...other].map((question, i) => examplesOf(question, 3 + 4 * i))
		});
	},
	/** Too few cases: a preview above the grey area, one with a step missing, one without any step, and none. */
	thread_pick: (): PointDetail => {
		const [happened, fault, late, delivery] = ['happened', 'fault', 'late', 'where'].map(
			(axis) => ({ variant: 'thread_pick_v2', axis })
		) as [typeof MAIL, typeof MAIL, typeof MAIL, typeof MAIL];
		return pointWith('thread_pick', {
			fits: [
				...[6, 4, 2].map((days) => fitOf(happened, at(days, 1))),
				fitOf(happened, at(0, 1), {
					...testedOn(0, 28),
					requirements: needsOf(happened, 14, 20, 12),
					curve: curveOf(
						[
							[25, 9, 14, 14, 15, 0.68],
							[50, 18, 31, 19, 15, 0.61],
							[100, 36, 58, 24, 15, 0.43]
						],
						28,
						0,
						12
					)
				}),
				fitOf(fault, at(0, 1), {
					...testedOn(0, 9),
					curve: curveOf(
						[
							[25, 4, 6, null],
							[50, 9, 13, 5, 5, 0.74],
							[100, 19, 27, 6, 4, 0.66]
						],
						9,
						0,
						6
					)
				}),
				fitOf(late, at(0, 1), {
					requirements: needsOf(late, 3, 2, 5),
					curve: curveOf(
						[
							[25, 1, 2, null],
							[50, 3, 4, null],
							[100, 6, 9, null]
						],
						0,
						0,
						0
					)
				}),
				fitOf(delivery, at(0, 1), { requirements: needsOf(delivery, 1, null, 4) })
			],
			training: [happened, fault, late, delivery].map((question, i) =>
				examplesOf(question, 70 - 18 * i)
			)
		});
	},
	/** A preview of the model for lessons that learned nothing, with eight terms. */
	lesson_supply: (): PointDetail =>
		pointWith('lesson_supply', {
			fits: [
				lessonFit(1, at(2, 1), {}),
				lessonFit(2, at(0, 1), { curve: NOTHING_LEARNED, ...testedOn(24, 0) })
			]
		}),
	/** One question with one fit, chosen and in force. */
	mail_reply_link: (): PointDetail =>
		pointWith('mail_reply_link', {
			fits: [
				fitOf(MAIL, at(6), {
					...chosen(49, 55, 60, 12),
					...testedOn(60, 0),
					curve: curveOf(
						[
							[25, 44, 74, 36, 33, 0.71],
							[50, 88, 155, 46, 33, 0.52],
							[100, 176, 300, 53, 33, 0.34]
						],
						60,
						60,
						52
					)
				})
			],
			training: [examplesOf(MAIL, 360)],
			learned: {
				switched_on: true,
				selected: [modelOf(MAIL, 12)],
				machines: [],
				here: null
			}
		}),
	turn_judge: manyQuestions,
	/** A chosen model for lessons, with more fits than its list shows. */
	skill_trigger: (): PointDetail =>
		pointWith('skill_trigger', {
			fits: [
				...[24, 22, 19, 16].map((days, i) => lessonFit(i + 1, at(days), {})),
				lessonFit(5, at(9), {
					decision: 'activated',
					reason: 'It holds back 21 of 100 lessons that do not apply',
					artifact_id: 5,
					curve: curveOf(
						[
							[25, 20, 70, 40, 44, 0.7],
							[50, 41, 141, 47, 44, 0.62],
							[100, 82, 290, 52, 44, 0.5]
						],
						76,
						76,
						33
					)
				}),
				lessonFit(6, at(5), {}),
				lessonFit(7, at(2), {
					decision: 'activated',
					reason: 'It holds back 38 of 100 lessons that do not apply',
					artifact_id: 7,
					curve: curveOf(
						[
							[25, 30, 96, 49, 51, 0.68],
							[50, 61, 190, 60, 51, 0.56],
							[100, 122, 402, 71, 51, 0.43]
						],
						88,
						88,
						41
					)
				})
			],
			learned: {
				switched_on: true,
				selected: [modelOf(LESSONS, 7, 'lessons')],
				machines: [],
				here: null
			}
		}),
	/** The model for lessons that was chosen last is damaged, so mike does not use it. */
	weasel_after: (): PointDetail =>
		pointWith('weasel_after', {
			fits: [
				lessonFit(1, at(9), {}),
				lessonFit(2, at(5), {
					decision: 'activated',
					unusable: 'it was changed after it was stored',
					reason: 'It holds back 38 of 100 lessons that do not apply',
					artifact_id: 2,
					curve: curveOf(
						[
							[25, 30, 96, 49, 51, 0.68],
							[50, 61, 190, 60, 51, 0.56],
							[100, 122, 402, 71, 51, 0.43]
						],
						88,
						88,
						41
					)
				}),
				lessonFit(3, at(1), {})
			]
		}),
	/** Two fits that recorded no curve. The model of the first was taken out of use, the second is on trial. */
	project_merge: (): PointDetail => {
		const question = { variant: 'project_merge_v1', axis: 'same_project' };
		return pointWith('project_merge', {
			fits: [
				fitOf(question, at(6), { ...chosen(49, 55, 60, 12), ...testedOn(64, 0) }),
				fitOf(question, at(1), {
					...kept(58, 64, 70, 13),
					...testedOn(70, 0),
					decision: 'candidate',
					reason: 'Right on 64 of 70 past cases, before 58, and not yet tried on real prompts'
				})
			],
			training: [examplesOf(question, 300)]
		});
	},
	/** A mike from before the curves: it sends neither them nor what a fit was tested on. */
	fleet_triage: (): PointDetail => {
		const many = manyQuestions();
		const older = (fit: Fit) =>
			without(without(without(without(fit, 'curve'), 'tested_on'), 'gain'), 'certainty');
		return agreeing({
			...detailFixture('fleet_triage'),
			sources: SOURCES,
			training: many.training,
			learned: many.learned,
			fits: many.fits.map(older)
		});
	}
} satisfies Record<string, () => PointDetail>;
