import { ApiError } from '$lib/api';
import { NoAnswerError } from '$lib/api/decisions';

/**
 * Blind checks: the operator answers a question mike has already answered, without seeing its answer.
 * Every answer of the API is copied field by field, so that a field which could give mike's answer away
 * goes no further than this file. Nothing here is cached: the facts of a check stay on its page.
 */

export interface BlindSession extends SessionName {
	last_prompt_at: string | null;
}

export interface BlindPoint {
	point: string;
	label: string | null;
	drawn: number;
	answered: number;
	unsure: number;
}

export interface SessionName {
	id: string;
	name: string;
	/** The name of its folder. Null for a session without one, and when this mike does not send it. */
	project: string | null;
}

export interface OpenBlindCheck {
	number: number;
	key: string;
	point: string;
	label: string | null;
	session: SessionName;
	drawn_at: string | null;
	closes_at: string | null;
}

export interface BlindAnswer {
	/** The exact word to type. */
	answer: string;
	description: string;
}

export interface BlindCheck {
	number: number;
	point: string;
	label: string | null;
	drawn_at: string | null;
	closes_at: string | null;
	decided_at: string | null;
	session: SessionName;
	instructions: string;
	answers: BlindAnswer[];
	facts: Record<string, unknown>;
	missing: string[];
	cut: string[];
}

export type BlindState =
	| { state: 'waiting' }
	| { state: 'stored'; answer: string | null; at: string | null; record_id: number | null }
	| { state: 'unknown'; why: string | null; at: string | null }
	| { state: 'taken_back'; why: string | null; at: string | null }
	| { state: 'closed' };

const ROOT = '/api/decisions/blind-checks';
const WEEK_MS = 7 * 24 * 60 * 60_000;

/** The status of a request that got no answer from mike. */
export const NO_ANSWER = 0;

type Fields = Record<string, unknown>;

const fieldsOf = (value: unknown): Fields =>
	typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Fields) : {};
const listOf = (value: unknown): Fields[] => (Array.isArray(value) ? value.map(fieldsOf) : []);
const textOf = (value: unknown): string => (typeof value === 'string' ? value : '');
const textOrNull = (value: unknown): string | null =>
	typeof value === 'string' && value !== '' ? value : null;
const numberOf = (value: unknown): number => (typeof value === 'number' ? value : 0);
const textsOf = (value: unknown): string[] =>
	Array.isArray(value) ? value.filter((one) => typeof one === 'string') : [];
/** What mike sends as the project of a session that has none. */
const NO_PROJECT = '(no project)';
const projectOf = (value: unknown): string | null =>
	value === NO_PROJECT ? null : textOrNull(value);
const sessionOf = (value: unknown): SessionName => {
	const { id, name, project } = fieldsOf(value);
	return { id: textOf(id), name: textOf(name), project: projectOf(project) };
};

/** When replies stop counting. A mike that does not send it still keeps to seven days. */
function closesAt(fields: Fields): string | null {
	const sent = textOrNull(fields.closes_at);
	const drawn = Date.parse(textOf(fields.drawn_at));
	if (sent !== null || Number.isNaN(drawn)) return sent;
	return new Date(drawn + WEEK_MS).toISOString();
}

async function send(method: 'GET' | 'POST', path: string, body?: unknown): Promise<Fields> {
	// Always in the words for a read: a lost draw is told in words of its own, and opening is one to its reader.
	const silent = () => new NoAnswerError('GET', path, NO_ANSWER);
	let res: Response;
	try {
		res = await fetch(path, {
			method,
			cache: 'no-store',
			headers: {
				accept: 'application/json',
				...(body === undefined ? {} : { 'content-type': 'application/json' })
			},
			...(body === undefined ? {} : { body: JSON.stringify(body) })
		});
	} catch {
		throw silent();
	}
	let answer: Fields | null;
	try {
		answer = fieldsOf(await res.json());
	} catch {
		// The parser's own message quotes the text it could not read, which may be facts.
		answer = null;
	}
	if (res.ok) {
		if (answer === null)
			throw new ApiError('The answer of mike could not be read.', res.status, path);
		return answer;
	}
	const sentence = textOrNull(answer?.error);
	// mike gives a reason with every refusal. A server error without one comes from the proxy in front of it.
	if (sentence === null && res.status >= 500) throw silent();
	throw new ApiError(sentence ?? 'mike refused this and gave no reason.', res.status, path);
}

const checkPath = (key: string) => `${ROOT}/${encodeURIComponent(key)}`;

/** The sessions a check can be drawn for, latest prompt first. */
export async function getBlindSessions(): Promise<BlindSession[]> {
	const { sessions } = await send('GET', `${ROOT}/sessions`);
	return listOf(sessions).map((one) => ({
		...sessionOf(one),
		last_prompt_at: textOrNull(one.last_prompt_at)
	}));
}

/** The points a check can be drawn for, with how many were answered. */
export async function getBlindPoints(): Promise<BlindPoint[]> {
	const { points } = await send('GET', ROOT);
	return listOf(points).map((one) => ({
		point: textOf(one.point),
		label: textOrNull(one.label),
		drawn: numberOf(one.drawn),
		answered: numberOf(one.answered),
		unsure: numberOf(one.unsure)
	}));
}

/** The checks that wait for an answer, newest first. */
export async function getOpenBlindChecks(): Promise<OpenBlindCheck[]> {
	const { checks } = await send('GET', `${ROOT}/open`);
	return listOf(checks).map((one) => ({
		number: numberOf(one.number),
		key: textOf(one.key),
		point: textOf(one.point),
		label: textOrNull(one.label),
		session: sessionOf(one.session),
		drawn_at: textOrNull(one.drawn_at),
		closes_at: closesAt(one)
	}));
}

/**
 * Draws one decision to check and answers with the key of its page. When mike took the draw and its
 * answer cannot be used, the answer is lost, just as when none came.
 */
export async function drawBlindCheck(point: string, sessionId: string): Promise<string> {
	const lost = () => new NoAnswerError('POST', ROOT);
	let key: string;
	try {
		key = textOf((await send('POST', ROOT, { point, session_id: sessionId })).key);
	} catch (err) {
		throw err instanceof ApiError && err.status >= 200 && err.status < 300 ? lost() : err;
	}
	if (key === '') throw lost();
	return key;
}

/** The facts of one check. The first call starts its clock, so only its page may make it, once it shows. */
export async function openBlindCheck(key: string): Promise<BlindCheck> {
	const sent = await send('POST', `${checkPath(key)}/open`);
	return {
		number: numberOf(sent.number),
		point: textOf(sent.point),
		label: textOrNull(sent.label),
		drawn_at: textOrNull(sent.drawn_at),
		closes_at: closesAt(sent),
		decided_at: textOrNull(sent.decided_at),
		session: sessionOf(sent.session),
		instructions: textOf(fieldsOf(sent.question).instructions),
		answers: listOf(sent.answers).map((one) => ({
			answer: textOf(one.answer),
			description: textOf(one.description)
		})),
		facts: fieldsOf(sent.facts),
		missing: textsOf(sent.missing),
		cut: textsOf(sent.cut)
	};
}

export async function getBlindState(key: string): Promise<BlindState> {
	const path = `${checkPath(key)}/state`;
	const sent = await send('GET', path);
	const why = textOrNull(sent.why);
	const at = textOrNull(sent.at);
	switch (sent.state) {
		case 'waiting':
			return { state: 'waiting' };
		case 'ready':
			// A reply was found and is about to be stored.
			return { state: 'waiting' };
		case 'stored':
			return {
				state: 'stored',
				answer: textOrNull(sent.answer),
				at,
				record_id: typeof sent.record_id === 'number' ? sent.record_id : null
			};
		case 'unknown':
		case 'taken_back':
			return { state: sent.state, why, at };
		case 'closed':
			return { state: 'closed' };
		default:
			throw new ApiError('The page does not know the state mike sent. Reload the page.', 200, path);
	}
}
