import type {
	PointDetail,
	PointsReport,
	PointState,
	PointSummary,
	PromptTimes,
	QuestionVersion,
	RetiredPoint,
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
			groups: 0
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
	// Every kind of evidence, and most of it proven.
	turn_judge: {
		why: '306 proven cases from 96 sessions or tasks to learn from.',
		volume: {
			eligible: 1602,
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
			examples: 306,
			groups: 96
		}
	},
	// Last answered by a model fitted to this point, which mike no longer uses.
	session_judge: { answered_by: { kind: 'learned', name: 'learned' } },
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
	thread_pick: {
		why: '4 proven cases from 3 sessions or tasks to learn from.',
		labels: { independent: { right: 3, total: 4 } },
		learning: { examples: 4, groups: 3 }
	},
	project_merge: {
		why: '16 proven cases from 9 sessions or tasks to learn from.',
		labels: { independent: { right: 11, total: 16 } },
		learning: { examples: 16, groups: 9 }
	},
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
	const states: Record<PointState, number> = { rule: 0, inactive: 0, unresolved: 0 };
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

/** Proven cases of one question, all from one writer. */
function provenCases(
	summary: PointSummary,
	axis: string,
	answers: { target: string; right: number }[]
): Partial<PointDetail> {
	const { examples, groups } = summary.learning;
	const share = examples / answers.length;
	return {
		training: answers.map(({ target, right }) => ({
			variant: summary.variants[0] ?? '',
			axis,
			target,
			writer: 'session',
			source: 'accepted_work',
			observes: 'Work built on the answer without a change.',
			role: 'fit',
			examples: share,
			groups: Math.min(share, groups),
			answered: share,
			answered_right: right,
			window_answered: share,
			window_answered_right: right,
			first_at: '2026-11-20T08:00:00Z',
			last_at: ago(400)
		}))
	};
}

/** The turn judge: examples, their sources, labels of every kind and three moves. */
function judgeDetail(summary: PointSummary): Partial<PointDetail> {
	const program = 'turn_judge_program_v2';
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
		moves: [],
		reviews: [],
		...provenDetail(summary)
	};
}

function provenDetail(summary: PointSummary): Partial<PointDetail> {
	switch (summary.point) {
		case 'turn_judge':
			return judgeDetail(summary);
		case 'thread_pick':
			return provenCases(summary, 'thread', [
				{ target: 'm1', right: 2 },
				{ target: 'none', right: 1 }
			]);
		case 'project_merge':
			return provenCases(summary, 'same_project', [
				{ target: 'true', right: 5 },
				{ target: 'false', right: 6 }
			]);
		default:
			return {};
	}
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
