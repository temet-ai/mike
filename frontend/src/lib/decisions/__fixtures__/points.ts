import type {
	Activation,
	FitPhase,
	LearnedModels,
	MachineUse,
	PointDetail,
	PointsReport,
	PointState,
	PointSummary,
	PromptTimes,
	QuestionVersion,
	Requirement,
	RetiredPoint,
	SelectedModel,
	WindowDays
} from '$lib/api/decisions';
import { REGISTRY } from './registry';
import { POINTS } from './weekly';

/** The time every fixture is seen from. */
export const NOW = Date.parse('2026-12-26T18:00:00Z');
export const MODEL = 'qwen3-4b-decisions-2';
/** Longer than anything in use, to show that names wrap. */
export const LONG_LABEL = 'Whether a very long name for a decision point wraps in its cell';
export const LONG_POINT = 'a_decision_point_whose_identifier_is_as_long_as_the_database_ok';
export const LONG_MODEL = 'a-model-whose-name-is-forty-letters-long';

const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();

type Change = { [K in keyof PointSummary]?: Partial<PointSummary[K]> | PointSummary[K] };

const NONE = { right: 0, total: 0 };

/** Figures that follow from the place in the list, so that they are the same on every run. */
function madeUp(at: number, days: WindowDays): PointSummary {
	const [point, label, area] = POINTS[at] as [string, string, string];
	const registry = REGISTRY[point] as (typeof REGISTRY)[string];
	const asked = (((at * 37) % 23) + 1) * 12 * days;
	const failed = at % 5;
	return {
		point,
		label,
		area,
		...registry,
		state: 'unresolved',
		why: `No proven case yet. Needs: ${registry.evidence.charAt(0).toLowerCase()}${registry.evidence.slice(1)}.`,
		policy: {
			mode: 'on',
			source: point.startsWith('fleet_') ? 'fleet' : 'setting',
			in_force: true,
			reason: null,
			exceptions: []
		},
		answered_by: {
			kind: 'model',
			name: MODEL,
			question_set: registry.variants[0] as string,
			at: ago(at + 3)
		},
		last_asked_at: ago(at + 3),
		last_applied_at: ago(at * 3 + 14),
		volume: {
			eligible: null,
			asked,
			answered: asked - failed,
			applied: Math.floor((asked - failed) * 0.8),
			timeouts: failed,
			errors: 0,
			refused: 0,
			by_rule: 0,
			reused: 0,
			by_fit: 0,
			lost: 0,
			bypassed: []
		},
		time: {
			calls: asked,
			p50_ms: 180 + ((at * 53) % 400),
			p95_ms: 600 + ((at * 97) % 900),
			end_to_end_p50_ms: null,
			end_to_end_p95_ms: null
		},
		labels: {
			independent: NONE,
			partial: NONE,
			claude: NONE,
			jev: NONE,
			silence: 0,
			own_model: 0,
			unknown: 0
		},
		effects: { recorded: 0, delivered: 0, failed: 0, last_at: null },
		learning: {
			examples: 0,
			groups: 0,
			last_fit_at: null,
			last_fit_result: null,
			selected: 0,
			loaded_on: null,
			served: 0,
			last_served_at: null,
			active: 0
		}
	};
}

const IDLE: Partial<PointSummary['volume']> = {
	asked: 0,
	answered: 0,
	applied: 0,
	timeouts: 0
};

/** One point for each case the pages have to tell apart. */
const SPECIAL: Record<string, Change> = {
	// A learned model answers two of its questions.
	turn_judge: {
		state: 'learned',
		why: 'A fitted model answers 2 of its questions. Right on 58 of 60 newer cases, before 49.',
		volume: {
			eligible: 1602,
			by_fit: 310,
			bypassed: [{ reason: 'the turn had no request', count: 61 }]
		},
		labels: {
			independent: { right: 124, total: 142 },
			claude: { right: 88, total: 97 },
			silence: 31,
			own_model: 4,
			unknown: 12
		},
		effects: { recorded: 90, delivered: 87, failed: 3, last_at: ago(20) },
		learning: {
			examples: 412,
			groups: 96,
			last_fit_at: ago(900),
			last_fit_result: 'activated',
			selected: 2,
			loaded_on: 1,
			served: 310,
			last_served_at: ago(6),
			active: 2
		}
	},
	// Two versions of the questions, and skips.
	supply_verdict: {
		volume: {
			eligible: 16020,
			asked: 15435,
			answered: 14542,
			applied: 11428,
			refused: 881,
			timeouts: 12,
			bypassed: [
				{ reason: 'already judged', count: 540 },
				{ reason: 'the session had ended', count: 45 }
			]
		},
		time: { p50_ms: 615, p95_ms: 1597, end_to_end_p50_ms: 740, end_to_end_p95_ms: 2410 },
		labels: { partial: { right: 18, total: 18 }, jev: { right: 134, total: 260 } }
	},
	change_author: { labels: { claude: { right: 58, total: 94 } } },
	mail_reply_link: { labels: { partial: { right: 90, total: 93 } } },
	// Settled in code: nothing is asked and nothing is recorded.
	lesson_shape: {
		state: 'rule',
		why: 'A rule in code settled 310 of 310 cases.',
		answered_by: { kind: 'rule', name: 'names_an_action' },
		last_asked_at: null,
		volume: { ...IDLE, by_rule: 310 }
	},
	// Few and some proven cases.
	thread_pick: { labels: { independent: { right: 3, total: 4 } } },
	project_merge: { labels: { independent: { right: 11, total: 16 } } },
	// Answered by another model than the rest, and only recorded.
	topic_merge: {
		policy: { mode: 'shadow' },
		answered_by: { name: 'small-judge-1' }
	},
	skill_trigger: {
		state: 'inactive',
		why: 'The point is off in the settings.',
		policy: { mode: 'off', reason: 'off: set in the settings' },
		last_asked_at: '2026-12-12T09:30:00Z',
		volume: IDLE
	},
	// Two workers of one fleet leave it out.
	fleet_triage: {
		policy: {
			exceptions: [
				{ fleet: 'search', worker: 'indexer', mode: 'off' },
				{ fleet: 'search', worker: null, mode: 'shadow' }
			]
		}
	},
	gate_blame: {
		state: 'inactive',
		why: 'Never asked: no work has reached this point yet.',
		answered_by: null,
		last_asked_at: null,
		last_applied_at: null,
		volume: IDLE
	},
	fleet_wake_check: {
		state: 'inactive',
		why: 'Never asked: no work has reached this point yet.',
		answered_by: null,
		last_asked_at: null,
		last_applied_at: null,
		volume: IDLE
	},
	weasel_after: {
		state: 'inactive',
		why: 'Not asked in the last 28 days.',
		last_asked_at: '2026-11-15T10:12:00Z',
		last_applied_at: '2026-11-15T10:12:00Z',
		volume: IDLE
	}
};

function changed(base: PointSummary, change: Change | undefined): PointSummary {
	const out: Record<string, unknown> = { ...base };
	for (const [key, value] of Object.entries(change ?? {})) {
		const before = out[key];
		const nested = (v: unknown) => typeof v === 'object' && v !== null && !Array.isArray(v);
		out[key] =
			nested(before) && nested(value) ? { ...(before as object), ...(value as object) } : value;
	}
	return out as unknown as PointSummary;
}

const LIVE = POINTS.flatMap(([point, label], at) => (label === null ? [] : [{ point, at }]));

export function pointFixture(point: string, days: WindowDays = 7): PointSummary {
	const found = LIVE.find((p) => p.point === point);
	if (found === undefined) throw new Error(`No ${point} in the fixture`);
	return changed(madeUp(found.at, days), SPECIAL[point]);
}

export function longNamedPoint(): PointSummary {
	return {
		...pointFixture('recall_topic'),
		point: LONG_POINT,
		label: LONG_LABEL,
		variants: [`${LONG_POINT}_v1`],
		answered_by: { kind: 'model', name: LONG_MODEL, question_set: `${LONG_POINT}_v1`, at: ago(9) }
	};
}

export function pointsFixture(days: WindowDays = 7, layerOn = true): PointsReport {
	const points = LIVE.map((p) => pointFixture(p.point, days));
	const states: Record<PointState, number> = { learned: 0, rule: 0, inactive: 0, unresolved: 0 };
	for (const point of points) states[point.state] += 1;
	return {
		generated_at: new Date(NOW).toISOString(),
		window_days: days,
		layer: layerOn
			? { on: true, reason: null }
			: { on: false, reason: 'off: the decisions toggle is off' },
		states,
		points
	};
}

/** The same point from a mike that does not send one of its fields. */
export function without<T extends object, K extends keyof T>(value: T, field: K): T {
	const copy = { ...value };
	delete copy[field];
	return copy;
}

function versionsOf(summary: PointSummary): QuestionVersion[] {
	return summary.variants.map((question_set, at) => ({
		question_set,
		hash: `${at}b7e2f0c94a16d83`.repeat(4),
		last_at: ago(14 + at * 600),
		record_id: 9001 + at,
		questions: {
			corrected: {
				type: 'noul',
				instructions:
					'Read the message and the turn before it. Does the message say that something in that turn was wrong or missing?',
				criteria: {
					true: 'It asks for a change to work the turn already reported as done.',
					false: 'It asks for new work, says thanks, or answers a question.'
				}
			},
			reaction: {
				type: 'choice',
				instructions: 'How did the operator react to the finished turn?',
				criteria: {
					accepted: 'Went on to other work, or said it was right.',
					corrected: 'Asked for the same work to be done differently.',
					unclear: 'Nothing in the message says which.'
				}
			},
			done: {
				type: 'score',
				instructions: 'How much of the request was done?',
				criteria: ['Nothing of it.', 'Part of it.', 'All of it.']
			}
		}
	}));
}

const DIGEST = '7fa09c'.repeat(10);

function machineUse(
	machine: string,
	axis: string,
	loaded: MachineUse['loaded'],
	change: Partial<MachineUse> = {}
): MachineUse {
	return {
		machine,
		variant: 'turn_judge_program_v2',
		axis,
		loaded,
		loaded_model: 12,
		loaded_at: ago(860),
		error: null,
		served: 0,
		served_model: null,
		last_served_at: null,
		...change
	};
}

/** Two chosen models. One answers on one machine while another machine still uses the model before it. */
function judgeModels(): LearnedModels {
	const chosen = (axis: string, model: number, reason: string): SelectedModel => ({
		variant: 'turn_judge_program_v2',
		axis,
		model,
		digest: DIGEST,
		since: ago(880),
		reason,
		kind: 'shared'
	});
	return {
		switched_on: true,
		selected: [
			chosen('corrected', 12, 'Right on 58 of 60 newer cases, before 49.'),
			chosen('reaction', 7, 'Right on 51 of 60 newer cases, before 44.')
		],
		machines: [
			machineUse('desk', 'corrected', 'loaded', {
				served: 180,
				served_model: 12,
				last_served_at: ago(6)
			}),
			machineUse('desk', 'reaction', 'loaded', {
				loaded_model: 7,
				served: 90,
				served_model: 7,
				last_served_at: ago(6)
			}),
			machineUse('laptop', 'corrected', 'loaded', {
				loaded_model: 10,
				served: 40,
				served_model: 10,
				last_served_at: ago(35)
			}),
			machineUse('laptop', 'reaction', 'corrupt', {
				loaded_model: 7,
				error: 'the file does not match its digest'
			}),
			machineUse('server', 'corrected', 'too_new', {
				error: 'the features of this build are older than the model'
			}),
			machineUse('studio', 'corrected', 'stopped', { loaded_model: null })
		],
		here: { machine: 'desk', lesson_model: null }
	};
}

/** The turn judge: examples, three fits, a rollback, three moves and machines that could not read a model or stopped using one. */
function learnedDetail(summary: PointSummary): Partial<PointDetail> {
	const [program, plain] = ['turn_judge_program_v2', 'turn_judge_v4'];
	const axis = 'corrected';
	/** What the window holds of each source: answered, and right. Together the point's proven cases. */
	const WINDOW = [
		[40, 34],
		[98, 87],
		[4, 3]
	];
	const move = {
		part: 'corrected',
		labels: null,
		from_right: null,
		to_right: null,
		difference_low: null,
		difference_high: null,
		decided_by: 'jev'
	};
	const fit = {
		variant: program,
		axis,
		manifest: 'c41d'.repeat(16),
		windows: {
			from: '2026-11-20T08:00:00Z',
			calibration_from: '2026-12-09T08:00:00Z',
			test_from: '2026-12-15T08:00:00Z',
			to: '2026-12-25T08:00:00Z'
		},
		counts: { true: 140, false: 272 },
		metrics: { brier: 0.081 },
		policy: { groups: 30, per_answer: 20 },
		train: 251,
		calibration: 101,
		reserved: 0,
		code_version: 'fit-3'
	};
	const need = (
		phase: FitPhase,
		what: string,
		have: number | null,
		want: number | null
	): Requirement => ({ variant: program, axis, phase, what, have, want, proof: null });
	const requirements = [
		need('test', 'separate sessions or tasks', 41, 30),
		need('train', 'cases with the second most common answer', 96, 20),
		need('calibration', 'cases', 18, 20)
	];
	const activation = { variant: program, axis, run_id: null, digest: DIGEST };
	return {
		training: [
			[
				'true',
				'operator',
				'operator_reply',
				'A reply that names the turn it corrects.',
				96,
				41,
				88
			],
			[
				'false',
				'session',
				'accepted_work',
				'Work built on the turn without a change.',
				210,
				60,
				180
			],
			[
				'true',
				'git',
				'reverted_change',
				'A commit that takes the change back.',
				6,
				5,
				4,
				'test_only'
			]
		].map(([target, writer, source, observes, examples, groups, right, role = 'fit'], at) => ({
			variant: program,
			axis,
			target: target as string,
			writer: writer as string,
			source: source as string,
			observes: observes as string,
			role: role as 'fit' | 'test_only',
			examples: examples as number,
			groups: groups as number,
			answered: examples as number,
			answered_right: right as number,
			window_answered: WINDOW[at]?.[0] ?? 0,
			window_answered_right: WINDOW[at]?.[1] ?? 0,
			first_at: '2026-11-20T08:00:00Z',
			last_at: ago(400)
		})),
		uses: [
			{
				consumer: 'Turn history',
				action: 'labelled',
				recorded: 61,
				delivered: 59,
				not_delivered: 2,
				overridden: 4,
				last_at: ago(20)
			},
			{
				consumer: 'Unmet asks',
				action: 'listed_again',
				recorded: 29,
				delivered: 28,
				not_delivered: 1,
				overridden: 0,
				last_at: ago(95)
			}
		],
		sources: [
			{
				axis,
				source: 'operator_reply',
				version: 2,
				writer: 'operator',
				role: 'fit',
				observes: 'A reply that names the turn it corrects.',
				reason: 'The reply says what was wrong.'
			},
			{
				axis,
				source: 'reverted_change',
				version: 1,
				writer: 'git',
				role: 'test_only',
				observes: 'A commit that takes the change back.',
				reason: 'It finds wrong turns only, so training on it would lean one way.'
			},
			{
				axis,
				source: 'decision_page_review',
				version: 1,
				writer: 'unknown',
				role: 'review',
				observes: 'A review written on this page.',
				reason: 'The page shows the answer while the review is written.'
			}
		],
		needs: requirements,
		learned: judgeModels(),
		label_sources: [
			['partial', 'follow_up_mail', 'session', 24, 4],
			['agreement', 'unsure_turns', 'claude', 11, 8],
			['agreement', 'turn_review', 'claude', 88, 9],
			['unknown', 'imported', 'unknown', 8, 4]
		].map(([group, source, writer, right, wrong]) => ({
			group: group as 'partial' | 'agreement' | 'unknown',
			source: source as string,
			writer: writer as string,
			whole_point: false,
			counted: source !== 'unsure_turns',
			right: right as number,
			wrong: wrong as number,
			last_at: ago(300)
		})),
		labels: { ...summary.labels, partial: { right: 24, total: 28 } },
		fits: [
			{
				...fit,
				id: 3,
				key: 'fit-3',
				requirements,
				at: ago(900),
				decision: 'activated',
				reason: 'Right on 58 of 60 newer cases, before 49.',
				before: { right: 49, total: 60 },
				after: { right: 58, total: 60 },
				gain: 0.15,
				gain_low: 0.06,
				gain_high: 0.24,
				certainty: 0.975,
				curve: [
					[25, 14, 62, 41, 0.66],
					[50, 28, 125, 49, 0.48],
					[100, 55, 251, 56, 0.29]
				].map(([percent, groups, cases, right, log_loss]) => ({
					percent: percent as number,
					groups: groups as number,
					cases: cases as number,
					right: right as number,
					tested: 60,
					tested_groups: 41,
					tested_whole: 60,
					right_if_same: 38,
					best_fixed: 38,
					log_loss: log_loss as number,
					why: null
				})),
				tested_on: { whole: 60, part: 0 },
				test: 60,
				artifact_id: 12,
				compared_with: null
			},
			{
				...fit,
				id: 2,
				key: 'fit-2',
				at: ago(3800),
				decision: 'kept',
				reason: 'The gain could be chance: the interval holds zero.',
				before: { right: 40, total: 52 },
				after: { right: 41, total: 52 },
				gain: 0.031,
				gain_low: -0.05,
				gain_high: 0.09,
				certainty: 0.95,
				curve: [],
				tested_on: { whole: 52, part: 0 },
				test: 52,
				artifact_id: 11,
				compared_with: 10
			},
			{
				...fit,
				id: 1,
				key: 'fit-1',
				variant: plain,
				at: ago(9000),
				decision: 'insufficient',
				reason: '18 sessions of the 30 a fit needs.',
				before: null,
				after: null,
				gain: null,
				gain_low: null,
				gain_high: null,
				certainty: null,
				curve: [],
				tested_on: null,
				test: 0,
				artifact_id: null,
				compared_with: null
			}
		],
		activations: [
			{
				...activation,
				id: 4,
				key: 'use-4',
				artifact_id: 12,
				previous_id: null,
				cause: 'better',
				reason: 'Right on 58 of 60 newer cases, before 49',
				at: ago(880),
				in_force: true
			},
			{
				...activation,
				id: 3,
				key: 'use-3',
				artifact_id: null,
				previous_id: 10,
				cause: 'worse_in_use',
				reason: 'Right on 30 of 44 since it was put in use, before 38',
				at: ago(2800),
				in_force: false
			},
			{
				...activation,
				id: 2,
				key: 'use-2',
				artifact_id: 10,
				previous_id: null,
				cause: 'better',
				reason: 'Right on 40 of 48 newer cases, before 34',
				at: ago(7000),
				in_force: false
			}
		],
		moves: [
			{
				...move,
				from_answerer: 'jev',
				to_answerer: 'made-up/small-judge-1',
				labels: 1200,
				from_right: 946,
				to_right: 992,
				difference_low: 0.0124,
				difference_high: 0.0641,
				source: 'https://example.com/comparison',
				moved_at: '2026-12-18T08:15:00Z',
				in_force: false,
				reverses: false
			},
			{
				...move,
				from_answerer: 'made-up/small-judge-1',
				to_answerer: 'jev',
				source: 'It fell behind for two days.',
				moved_at: '2026-12-20T08:15:00Z',
				in_force: false,
				reverses: true
			},
			{
				...move,
				from_answerer: 'jev',
				to_answerer: `local/${MODEL}`,
				source: 'The outside model is no longer used.',
				moved_at: '2026-12-26T11:51:00Z',
				in_force: true,
				decided_by: `local/${MODEL}`,
				reverses: false
			}
		]
	};
}

/** One machine that keeps the time, one that does not, and one with too few prompts to say. */
function promptTimes(): PromptTimes[] {
	const row = (
		machine: string,
		prompts: number,
		in_time: number,
		at_step = false
	): PromptTimes => ({
		at_step,
		machine,
		prompts,
		in_time,
		half_reported: 0,
		skipped: 7,
		lessons_in_time: in_time + 1,
		p50_ms: 310,
		p95_ms: 590 + (prompts - in_time) * 20,
		last_at: ago(9)
	});
	return [
		row('desk', 100, 97),
		row('laptop', 100, 87),
		row('server', 31, 31),
		row('desk', 100, 71, true)
	];
}

export function detailFixture(point: string, days: WindowDays = 7): PointDetail {
	return detailOf(pointFixture(point, days), days);
}

export function detailOf(summary: PointSummary, days: WindowDays = 7): PointDetail {
	const { volume, time } = summary;
	const model = summary.answered_by?.name ?? MODEL;
	const called = volume.asked > 0;
	return {
		...summary,
		window_days: days,
		layer: { on: true, reason: null },
		answering_since: summary.answered_by === null ? null : '2026-12-26T11:51:00Z',
		earlier: called
			? { model: 'jev', calls: 2400, p50_ms: 363, p95_ms: 877, last_at: '2026-12-26T11:50:00Z' }
			: null,
		prompt_times: summary.point === 'lesson_supply' ? promptTimes() : [],
		questions: summary.last_asked_at === null ? [] : versionsOf(summary),
		versions: called
			? summary.variants.map((question_set, at) => ({
					question_set,
					model,
					calls: volume.asked,
					answered: volume.answered,
					p50_ms: time.p50_ms,
					p95_ms: (time.p95_ms ?? 0) + at * 120,
					first_at: ago(4000 + at),
					last_at: ago(14 + at * 600)
				}))
			: [],
		machines: called
			? ['laptop', 'desk'].map((machine, at) => ({
					machine,
					model,
					calls: Math.round(volume.asked / 2),
					answered: Math.round(volume.asked / 2),
					p50_ms: (time.p50_ms ?? 0) - at * 60,
					p95_ms: (time.p95_ms ?? 0) - at * 200,
					last_at: ago(14)
				}))
			: [],
		failures:
			volume.timeouts > 0
				? [
						{
							outcome: 'timeout',
							error: 'no answer within 900 ms',
							count: volume.timeouts,
							last_at: ago(75)
						}
					]
				: [],
		uses: [],
		label_sources: [],
		training: [],
		sources: [],
		needs: [],
		fits: [],
		activations: [],
		learned: {
			switched_on: true,
			selected: [],
			machines: [],
			here: { machine: 'desk', lesson_model: null }
		},
		moves: [],
		reviews: [],
		...(summary.point === 'turn_judge' ? learnedDetail(summary) : {})
	};
}

/** The model for lessons: chosen, taken back by a person, or taken back by mike. */
function lessonPoint(chosen: boolean, cause: 'by_hand' | 'worse_in_use'): PointDetail {
	const base = detailFixture('lesson_supply');
	const [variant, axis] = ['lesson_supply_v5', 'applies'];
	const change = { variant, axis, run_id: null, digest: null };
	const need = (
		phase: FitPhase,
		what: string,
		have: number,
		want: number | null,
		proof: string | null = null
	): Requirement => ({ variant, axis, phase, what, have, want, proof });
	const needs = [
		need('train', 'lessons that applied', 210, 100),
		need('train', 'separate sessions', 88, null),
		need(
			'test',
			'sessions where a known lesson applied, to hold it back',
			80,
			75,
			'loses_used_lessons'
		),
		need(
			'test',
			'sessions sent a known lesson by the draw, to send it unasked',
			4,
			30,
			'too_few_drawn_families'
		)
	];
	const taken: Activation = {
		...change,
		id: 3,
		key: 'lessons:3:out',
		artifact_id: null,
		previous_id: 3,
		cause,
		reason:
			cause === 'by_hand'
				? 'It held back a lesson the work needed'
				: 'Sessions used 9 of the 60 lessons it held back',
		at: ago(60),
		in_force: false
	};
	return {
		...base,
		learned: {
			switched_on: true,
			selected: chosen
				? [
						{
							variant,
							axis,
							model: 3,
							digest: null,
							since: ago(700),
							reason: 'It holds back 38 of 100 lessons that do not apply.',
							kind: 'lessons'
						}
					]
				: [],
			machines: [
				{
					...machineUse('desk', axis, null),
					variant,
					loaded_model: null,
					loaded_at: null,
					served: 210,
					served_model: 3,
					last_served_at: ago(65)
				}
			],
			here: { machine: 'desk', lesson_model: chosen ? 3 : null }
		},
		needs,
		fits: [
			{
				key: 'lessons:3',
				id: 3,
				variant,
				axis,
				at: ago(710),
				manifest: 'c41d'.repeat(16),
				decision: 'activated',
				reason: 'It holds back 38 of 100 lessons that do not apply',
				before: null,
				after: null,
				gain: null,
				gain_low: null,
				gain_high: null,
				certainty: null,
				train: 402,
				calibration: 120,
				test: 88,
				reserved: null,
				curve: [],
				tested_on: null,
				requirements: needs,
				windows: null,
				counts: {},
				metrics: {},
				policy: {},
				artifact_id: 3,
				compared_with: null,
				code_version: null
			}
		],
		activations: [
			...(chosen ? [] : [taken]),
			{
				...change,
				id: 3,
				key: 'lessons:3',
				artifact_id: 3,
				previous_id: null,
				cause: 'better',
				reason: 'It holds back 38 of 100 lessons that do not apply',
				at: ago(700),
				in_force: chosen
			}
		]
	};
}

/** The steps between a chosen model and one that answers, and what taking a model back leaves. */
export const LEARNED_CASES = {
	not_loaded: (): PointDetail => withModels({ machines: [] }),
	not_answering: (): PointDetail =>
		withModels({ machines: [machineUse('desk', 'corrected', 'loaded')] }),
	switched_off: (): PointDetail => withModels({ switched_on: false }),
	lesson_chosen: (): PointDetail => lessonPoint(true, 'by_hand'),
	lesson_by_hand: (): PointDetail => lessonPoint(false, 'by_hand'),
	lesson_by_mike: (): PointDetail => lessonPoint(false, 'worse_in_use')
};

/** The turn judge with other facts about its chosen models, none of which answers. */
function withModels(change: Partial<LearnedModels>): PointDetail {
	const judge = detailFixture('turn_judge');
	return {
		...judge,
		state: 'unresolved',
		why: 'A fitted model is chosen for 2 of its questions, and it has not answered yet.',
		learning: { ...judge.learning, active: 0, served: 0 },
		volume: { ...judge.volume, by_fit: 0 },
		learned: { ...judge.learned, ...change }
	};
}

export function retiredFixture(): { points: RetiredPoint[] } {
	return {
		points: POINTS.filter(([, label]) => label === null).map(([name], at) => ({
			name,
			first_asked_at: '2026-11-09T07:00:00Z',
			last_asked_at: at === 3 ? null : `2026-12-${String(10 + at)}T07:00:00Z`,
			records: at * 811 + 4,
			labelled: at * 3,
			question_sets: [`${name}_v1`],
			use: 'How often the outside model and a rule in code gave the same answer.'
		}))
	};
}
