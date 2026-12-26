import { ApiError } from '$lib/api';
import { NoAnswerError } from './decisions';

async function sentenceOf(res: Response): Promise<string> {
	try {
		const answer = (await res.json()) as { error?: unknown };
		return typeof answer.error === 'string' ? answer.error : '';
	} catch {
		// A body that is not JSON carries no sentence of mike's.
		return '';
	}
}

/**
 * One request and its JSON answer. A refusal carries mike's own sentence. When nothing answers, or a
 * server in front of mike answers in its place, it says so instead of showing the browser's words.
 */
export async function sendJson<T>(method: string, path: string, body?: unknown): Promise<T> {
	const request: RequestInit = {
		method,
		headers: {
			accept: 'application/json',
			...(body === undefined ? {} : { 'content-type': 'application/json' })
		},
		...(body === undefined ? {} : { body: JSON.stringify(body) })
	};
	let res: Response;
	try {
		res = await fetch(path, request);
	} catch {
		throw new NoAnswerError(method, path);
	}
	if (res.ok) return (await res.json()) as T;
	const sentence = await sentenceOf(res);
	if (sentence !== '') throw new ApiError(sentence, res.status, path);
	if (res.status >= 500) throw new NoAnswerError(method, path, res.status);
	throw new ApiError(`${method} ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
}
