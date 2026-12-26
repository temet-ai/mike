import { decisionsAnswer, type Answer } from '$lib/decisions/__fixtures__/api';
import { NOW } from '$lib/decisions/__fixtures__/points';

/** Everything here is invented. Times count back from the time every decisions fixture is seen from. */
export const minutesAgo = (minutes: number) => new Date(NOW - minutes * 60_000).toISOString();
const DAY = 24 * 60;

export const KEY = '00000000-0000-4000-8000-000000000101';
export const SESSION = '00000000-0000-4000-8000-000000000001';
export const RECORD_ID = 990417;
/** A fact that is easy to look for wherever it should not be. */
export const SECRET_FACT = 'The heron keeps its own calendar.';

const [TIDY, READER, NOTES, TABLE, INDEX] = [
	'tidy the export script',
	'rewrite the reader so that the date column keeps its order in every file',
	'draft the release notes',
	'why does the second table stay empty',
	'plan for the new index'
];

export const sessionsFixture = () => [
	{ id: SESSION, name: TIDY, project: 'ledger', last_prompt_at: minutesAgo(3) },
	{
		id: '00000000-0000-4000-8000-000000000002',
		name: READER,
		project: 'ledger',
		last_prompt_at: minutesAgo(41)
	},
	{
		id: '00000000-0000-4000-8000-000000000003',
		name: NOTES,
		project: 'atlas',
		last_prompt_at: minutesAgo(130)
	},
	{
		id: '00000000-0000-4000-8000-000000000004',
		name: TABLE,
		project: 'atlas',
		last_prompt_at: minutesAgo(310)
	},
	{
		id: '00000000-0000-4000-8000-000000000005',
		name: INDEX,
		project: 'harbour',
		last_prompt_at: minutesAgo(DAY + 60)
	}
];

/** A name of 200 characters. */
export const LONG_NAME = 'sort the letters of the old archive by the hand that wrote them, '
	.repeat(4)
	.replace(/^(.{199}).*$/, '$1.');

export const manySessionsFixture = (length = 24) =>
	Array.from({ length }, (_, i) => ({
		id: `00000000-0000-4000-8000-0000000000${String(i + 10)}`,
		name: i === 2 ? LONG_NAME : `${[TIDY, NOTES, TABLE, INDEX][i % 4]} ${i + 1}`,
		project: ['ledger', 'atlas', 'harbour'][i % 3] as string,
		last_prompt_at: minutesAgo(i * i * 7 + 2)
	}));

export const countsFixture = () => [
	{ point: 'prod_detect', label: 'Prod detection', drawn: 6, answered: 4, unsure: 1 },
	{ point: 'turn_judge', label: 'Turn judge', drawn: 1, answered: 0, unsure: 0 },
	{ point: 'mail_reply_link', label: 'Mail reply linkage', drawn: 0, answered: 0, unsure: 0 },
	{ point: 'session_judge', label: 'Session judge', drawn: 2, answered: 2, unsure: 0 }
];

const closing = (minutes: number) => ({
	drawn_at: minutesAgo(minutes),
	closes_at: minutesAgo(minutes - 7 * DAY)
});

export const openChecksFixture = () => [
	{
		number: 14,
		key: KEY,
		point: 'prod_detect',
		label: 'Prod detection',
		session: { id: SESSION, name: TIDY, project: 'ledger' },
		...closing(48)
	},
	{
		number: 11,
		key: '00000000-0000-4000-8000-000000000102',
		point: 'session_judge',
		label: 'Session judge',
		session: { id: '00000000-0000-4000-8000-000000000002', name: READER, project: 'ledger' },
		...closing(DAY + 620)
	}
];

const REPORT =
	'The last run of the export finished and the archive opened. I checked the three tables that changed and the counts are the same as before.\n\nWhat is left is the date column: two of the files still carry the old order, so the totals of March stand under April. I can fix that in the reader or in the files.';

export const checkFixture = () => ({
	number: 14,
	point: 'prod_detect',
	label: 'Prod detection',
	...closing(48),
	decided_at: minutesAgo(2 * DAY + 100),
	session: { id: SESSION, name: TIDY, project: 'ledger' },
	question: {
		key: 'prod_detect',
		type: 'yes_no',
		instructions: 'Does this message only tell the session to go on, with nothing new in it?'
	},
	answers: [
		{ answer: 'yes', description: 'The message only tells the session to carry on.' },
		{ answer: 'no', description: 'The message adds a wish, a correction, a question or a fact.' },
		{
			answer: 'unsure',
			description: 'The facts do not settle it.'
		}
	],
	facts: {
		message: 'go on then',
		note: SECRET_FACT,
		last_answer: REPORT,
		earlier_messages: [
			{ id: 'm1', queued_at: minutesAgo(2 * DAY + 400), body: REPORT },
			{
				id: 'm2',
				queued_at: minutesAgo(2 * DAY + 300),
				body: 'Do both.',
				to: { name: 'reader' }
			}
		],
		tool_calls: [{ step: 1, tool: 'Read', file: 'reader.ts' }]
	} as Record<string, unknown>,
	missing: ['previous_note'],
	cut: ['tool_calls']
});

export type CheckFixture = ReturnType<typeof checkFixture>;

/** Ten answers, a session name of two lines and facts of about 40,000 characters. */
export const longCheckFixture = (): CheckFixture => ({
	...checkFixture(),
	point: 'mail_reply_link',
	label: 'Mail reply linkage',
	session: { id: SESSION, name: READER, project: 'ledger' },
	question: {
		key: 'mail_reply_link',
		type: 'choice',
		instructions:
			"A session is replying to a colleague. Which of the colleague's earlier messages to it does the reply answer? A reply answers a message when it gives what that message asked for, says why it cannot, or corrects it. A reply that only thanks its reader answers the last message before it. Where two messages ask for the same thing, the later one counts. A reply that starts a subject of its own answers none of them, even when it was written straight after one of them and even when it opens with a greeting."
	},
	answers: [
		...Array.from({ length: 8 }, (_, i) => ({
			answer: `m${i + 1}`,
			description: `The reply answers message ${i + 1}, about the date column of the export.`
		})),
		{ answer: 'none', description: 'The reply answers none of these messages.' },
		{ answer: 'unsure', description: '' }
	],
	facts: {
		reply: SECRET_FACT,
		earlier_messages: Array.from({ length: 120 }, (_, i) => ({
			id: `m${i + 1}`,
			queued_at: minutesAgo(3 * DAY - i * 9),
			body: REPORT
		}))
	},
	missing: [],
	cut: []
});

/** A time as the server writes it, in the zone it runs in. */
const serverTime = (minutes: number) => minutesAgo(minutes).replace(/\.\d+Z$/, '.246601+00:00');

/** Five answers that take two lines each, with raw times in them as the server sends them. */
export const timesCheckFixture = (): CheckFixture => {
	const asked = [2 * DAY + 420, 2 * DAY + 404, 2 * DAY + 394];
	return {
		...longCheckFixture(),
		session: { id: SESSION, name: TIDY, project: 'ledger' },
		question: {
			key: 'mail_reply_link',
			type: 'choice',
			instructions: `A session replied to a colleague at ${serverTime(2 * DAY + 390)}. Which of the colleague's earlier messages does the reply answer?`
		},
		answers: [
			...asked.map((minutes, i) => ({
				answer: `m${i + 1}`,
				description: `The reply answers the message queued at ${serverTime(minutes)}, about the export.`
			})),
			{
				answer: 'none',
				description:
					'The reply answers none of these messages; it starts a new subject or thanks its reader.'
			},
			{ answer: 'unsure', description: 'The facts do not settle it.' }
		],
		facts: {
			reply: SECRET_FACT,
			earlier_messages: asked.map((minutes, i) => ({
				id: `m${i + 1}`,
				queued_at: serverTime(minutes),
				body: REPORT
			}))
		},
		missing: ['the reply before this one']
	};
};

export interface StateFixture {
	state: string;
	answer?: string | null;
	why?: string | null;
	record_id?: number | null;
	at?: string | null;
}

export const waiting = (): StateFixture => ({ state: 'waiting', answer: null, why: null });
export const stored = (answer = 'yes'): StateFixture => ({
	state: 'stored',
	answer,
	why: null,
	record_id: RECORD_ID,
	at: minutesAgo(1)
});
export const unknown = (why: string, at = minutesAgo(1)): StateFixture => ({
	state: 'unknown',
	why,
	at
});
export const takenBack = (why: string): StateFixture => ({
	state: 'taken_back',
	why,
	at: minutesAgo(1)
});
export const closed = (): StateFixture => ({ state: 'closed', answer: null, why: null });

export const UNKNOWN_WHYS = [
	'not_an_answer',
	'more_than_the_answer',
	'pasted',
	'before_the_page_opened',
	'not_independent',
	'author_unknown',
	'answered_twice'
];
export const TAKEN_BACK_WHYS = [...UNKNOWN_WHYS, 'not_the_same_reply', 'left_out'];

export const refusal = (status: number, error?: string): Answer => ({
	status,
	body: error === undefined ? null : { error }
});

export interface Call {
	method: string;
	path: string;
	body: unknown;
}

/** A made-up mike with blind checks. Each part can be swapped while a page is open. */
export class BlindWorld {
	sessions: Answer = { body: { sessions: sessionsFixture() } };
	counts: Answer = { body: { points: countsFixture() } };
	points: Answer | null = null;
	open: Answer = { body: { checks: openChecksFixture() } };
	draw: Answer = {
		body: { number: 15, key: KEY, point: 'prod_detect', path: `/decisions/check/${KEY}` }
	};
	check: Answer = { body: checkFixture() };
	state: Answer = { body: waiting() };
	/** Nothing answers at all. */
	silent = false;
	calls: Call[] = [];

	answer(method: string, path: string, body: unknown = null): Answer {
		this.calls.push({ method, path, body });
		const { pathname } = new URL(path, 'http://localhost');
		const rest = pathname.replace('/api/decisions/blind-checks', '');
		if (rest === pathname) {
			if (pathname === '/api/decisions/points' && this.points !== null) return this.points;
			return decisionsAnswer(path) ?? refusal(404);
		}
		if (rest === '') return method === 'POST' ? this.draw : this.counts;
		if (rest === '/sessions') return this.sessions;
		if (rest === '/open') return this.open;
		if (rest.endsWith('/open')) return method === 'POST' ? this.check : refusal(405);
		return rest.endsWith('/state') ? this.state : refusal(404);
	}

	count(method: string, end: string): number {
		return this.calls.filter((call) => call.method === method && call.path.endsWith(end)).length;
	}

	fetch = async (input: RequestInfo | URL, init?: RequestInit): Promise<Response> => {
		if (this.silent) throw new TypeError('Failed to fetch');
		const { status = 200, body } = this.answer(
			init?.method ?? 'GET',
			String(input),
			init?.body ? JSON.parse(String(init.body)) : null
		);
		return new Response(body === null ? '' : JSON.stringify(body), { status });
	};
}

/** What the server must not send, and what the page must not show when it does. */
export const LEAKS = {
	model: 'granite-made-up-7b',
	model_answer: 'answer-of-the-model',
	probability: 0.7319,
	stratum: 'stratum-near-the-line',
	chance: 0.0417,
	is_uniform: 'uniform-draw',
	mike_agreed: 83117,
	compared: 91773,
	applied: 'mike-went-ahead'
};
