import type { Question, RecordDetail, RecordLine, RecordPage, Review } from '$lib/api/decisions';
import { MODEL, NOW } from './points';

const ago = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();

const SESSION = '00000000-0000-4000-8000-000000000001';

export function recordLine(id: number, change: Partial<RecordLine> = {}): RecordLine {
	return {
		id,
		at: ago((9100 - id) * 11),
		mode: 'on',
		question_set: 'mail_reply_link_v3',
		model: MODEL,
		outcome: 'ok',
		error: null,
		answer: 'm3',
		probability: 0.35,
		question_count: 1,
		applied: 'chosen',
		latency_ms: 1132,
		machine: 'desk',
		session: { uuid: SESSION, title: 'Rework the search page' },
		request_id: 501,
		operator_turn_id: 77,
		evidence: null,
		...change
	};
}

/** Newest first: an answer proven wrong, a clue, a reviewer, several questions, and a call without an answer. */
export function recordsFixture(): RecordPage {
	return {
		records: [
			recordLine(9010, {
				evidence: { group: 'proven', verdict: 'wrong', writer: 'git', source: 'reply_header' }
			}),
			recordLine(9009, {
				answer: 'true',
				probability: 0.996,
				applied: 'held',
				evidence: { group: 'partial', verdict: 'wrong', writer: 'session', source: 'follow_up' }
			}),
			recordLine(9008, {
				evidence: { group: 'agreement', verdict: 'wrong', writer: 'claude', source: 'review' }
			}),
			recordLine(9007, { answer: null, probability: null, question_count: 5, applied: 'labelled' }),
			recordLine(9006, {
				answer: null,
				probability: null,
				question_count: 0,
				outcome: 'timeout',
				error: 'no answer within 900 ms',
				applied: null,
				latency_ms: null,
				session: null,
				request_id: null,
				operator_turn_id: null
			}),
			recordLine(9005, {
				session: {
					uuid: SESSION,
					title: 'A session with a long title that takes more than one line of its cell'
				}
			})
		],
		next_before: 9005
	};
}

const OPTIONS: Record<string, string> = {
	m1: 'The build is green again, so it can be merged.',
	m2: 'Which port does the preview use?',
	m3: 'Could you look at the search page next?',
	m10: 'The report is ready to read.'
};

/** One choice, proven wrong, and used in another way than the model answered. */
export function recordFixture(change: Partial<RecordDetail> = {}): RecordDetail {
	return {
		...recordLine(9010),
		point: 'mail_reply_link',
		label: 'Mail reply linkage',
		served_model: MODEL,
		thresholds: {},
		facts: {
			reply: 'Yes, starting on it now.\n\nI will send the first version this afternoon.',
			messages: Object.entries(OPTIONS).map(([id, body], at) => ({
				id,
				queued_at: ago(1200 - at * 30),
				body: `${body}\n\nI am here until five.`
			})),
			sender: 'worker-2'
		},
		questions: {
			parent: {
				type: 'choice',
				instructions: 'Which earlier message does this reply answer?',
				criteria: OPTIONS
			}
		},
		answers: {
			parent: {
				type: 'choice',
				choice: 'm3',
				probabilities: { m1: 0.21, m2: 0.31, m3: 0.35, m10: 0.13 }
			}
		},
		composed: null,
		missing: [],
		cut: ['the oldest 4 messages'],
		sources: [],
		not_offered: [
			{
				item: 'The weekly summary',
				question_key: 'parent',
				by: 'the time limit of two days',
				score: 0.12
			}
		],
		items: [
			{
				question_key: 'parent',
				item: 'reply-1',
				model_answer: 'm3',
				probability: 0.35,
				used: 'm2',
				method: 'local_model',
				changed_because: 'the reply names the port',
				compared: [{ method: 'learned', answer: 'm2', probability: 0.58 }],
				uses: [
					{
						consumer: 'Mail threads',
						action: 'link',
						destination: 'the thread of m2',
						status: 'delivered',
						receipt: 'r-1',
						delivered_at: ago(980),
						failure: null
					}
				]
			}
		],
		later: [
			{
				group: 'agreement',
				question_key: 'parent',
				verdict: 'wrong',
				value: 'm2',
				writer: 'claude',
				source: 'review',
				at: ago(500),
				detail: null
			},
			{
				group: 'proven',
				question_key: 'parent',
				verdict: 'wrong',
				value: 'm2',
				writer: 'session',
				source: 'reply_header',
				at: ago(400),
				detail: null
			},
			{
				group: 'partial',
				question_key: 'parent',
				verdict: 'right',
				value: null,
				writer: 'session',
				source: 'follow_up',
				at: ago(700),
				detail: null
			}
		],
		links: { message_uuid: null, commit_sha: null, fleet_run_id: null, seat: null },
		reviews: [],
		...change
	};
}

/** An old decision that a model fitted to its point answered. mike no longer has such models. */
export function learnedFixture(): RecordDetail {
	const old = recordFixture();
	return {
		...old,
		id: 9012,
		at: '2026-12-22T09:20:00Z',
		model: 'learned',
		served_model: 'local/learned',
		latency_ms: 0,
		items: old.items.map((item) => ({
			...item,
			used: 'm3',
			method: 'learned' as const,
			changed_because: null,
			compared: [{ method: 'local_model', answer: 'm2', probability: 0.44 }]
		}))
	};
}

/** Several questions of every kind in one call, with nothing known about them afterwards. */
export function severalQuestionsFixture(): RecordDetail {
	const item = (question_key: string, answer: string, used: string | null) => ({
		question_key,
		item: `turn-1/${question_key}`,
		model_answer: answer,
		probability: 0.83,
		used,
		method: 'local_model' as const,
		changed_because: null,
		compared: [],
		uses: []
	});
	return recordFixture({
		id: 9007,
		answer: null,
		probability: null,
		question_count: 3,
		applied: 'labelled',
		questions: {
			corrected: {
				type: 'noul',
				instructions: 'Does the message correct the turn before it?',
				criteria: { true: 'It asks for a change to finished work.', false: 'It does not.' }
			},
			reaction: {
				type: 'choice',
				instructions: 'How did the operator react?',
				criteria: { accepted: 'Went on to other work.', corrected: 'Asked for a change.' }
			},
			done: {
				type: 'score',
				instructions: 'How much of the request was done?',
				criteria: ['Nothing of it.', 'Part of it.', 'All of it.']
			}
		},
		answers: {
			corrected: { type: 'noul', noul: 0.83 },
			reaction: {
				type: 'choice',
				choice: 'corrected',
				probabilities: { accepted: 0.004, corrected: 0.996 }
			},
			done: { type: 'score', score: 1.2, probabilities: {} }
		},
		missing: null,
		cut: null,
		not_offered: [],
		items: [
			item('corrected', 'true', 'true'),
			item('reaction', 'corrected', 'accepted'),
			item('done', '1.2', null)
		],
		later: []
	});
}

/** Questions of the turn judge as an earlier version stored them: in parts, and one without its answers. */
export const QUESTIONS_IN_PARTS: Record<string, Question> = {
	asks_again: {
		type: 'noul',
		instructions: {
			note: 'A next step does not count',
			compare: ['request', 'next_message'],
			question: 'Does the next message ask again for the same thing?'
		}
	},
	names_an_error: {
		type: 'noul',
		instructions: 'Does the next message name a fault?',
		criteria: {
			true: { what: 'It points at a fault', examples: ['the kiln is still cold', 'wrong glaze'] },
			false: { what: 'It goes on', examples: ['now the bowls'] }
		}
	}
};

/** One decision with the questions that are stored in parts. */
export function partsFixture(keys = Object.keys(QUESTIONS_IN_PARTS)): RecordDetail {
	return {
		...severalQuestionsFixture(),
		id: 9011,
		question_count: keys.length,
		questions: Object.fromEntries(
			Object.entries(QUESTIONS_IN_PARTS).filter(([key]) => keys.includes(key))
		),
		answers: Object.fromEntries(keys.map((key) => [key, { type: 'noul', noul: 0.2 }])),
		items: []
	};
}

export function unansweredFixture(): RecordDetail {
	return recordFixture({
		id: 9006,
		answer: null,
		probability: null,
		question_count: 0,
		outcome: 'timeout',
		error: 'no answer within 900 ms',
		applied: null,
		latency_ms: null,
		answers: null,
		not_offered: [],
		items: [],
		later: [],
		missing: ['the earlier replies'],
		cut: [],
		session: null,
		request_id: null
	});
}

export function reviewFixture(change: Partial<Review> = {}): Review {
	return {
		record_id: 9010,
		question_key: 'parent',
		axis: 'parent',
		state: 'settled',
		value: 'm2',
		answered: 'm3',
		cause: 'wording',
		remedy: 'The question now names the sender.',
		at: ago(20),
		assisted: true,
		reviewer: null,
		checked_after: 4,
		right_after: 3,
		...change
	};
}
