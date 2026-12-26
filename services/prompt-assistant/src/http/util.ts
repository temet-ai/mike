import type { IncomingMessage, ServerResponse } from 'node:http';

const MAX_BODY_BYTES = 1024 * 1024;

const LOOPBACK_NAMES = ['127.0.0.1', 'localhost', '[::1]'];

/**
 * Whether the Host header names this machine or the address the service was told to bind.
 * A web page whose own name points at 127.0.0.1 sends that name, and is refused.
 */
export function isThisMachine(host: string | undefined, bound: string): boolean {
	const name = (host ?? '').replace(/:\d+$/, '').toLowerCase();
	return LOOPBACK_NAMES.includes(name) || (name !== '' && name === bound.toLowerCase());
}

/** A form on another site can send a body of any other type here without the browser asking first. */
export function isJson(contentType: string | undefined): boolean {
	return contentType?.split(';')[0]?.trim().toLowerCase() === 'application/json';
}

export async function readJsonBody(req: IncomingMessage): Promise<unknown> {
	const chunks: Buffer[] = [];
	let total = 0;
	for await (const chunk of req) {
		total += (chunk as Buffer).byteLength;
		if (total > MAX_BODY_BYTES) {
			throw new Error('request body too large');
		}
		chunks.push(chunk as Buffer);
	}
	if (chunks.length === 0) return {};
	const raw = Buffer.concat(chunks).toString('utf8');
	if (raw.trim() === '') return {};
	return JSON.parse(raw);
}

/**
 * A conversation id must be exactly a UUID — no path segments, no `..`, no
 * encoded slash. Checked BEFORE the id is used to build a filesystem path
 * (`store/conversations.ts` does `path.join(stateDir, 'conversations',
 * \`${id}.json\`)`), so a value like `..%2Fbudget-ledger` (which contains no
 * literal `/` and so still matches the route's `[^/]+` path segment, but
 * decodes to `../budget-ledger`) is rejected here rather than reaching
 * `path.join` (G15).
 */
const UUID_PATTERN = /^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;

export function isValidConversationId(id: string): boolean {
	return UUID_PATTERN.test(id);
}

export function sendJson(res: ServerResponse, status: number, body: unknown): void {
	const payload = JSON.stringify(body);
	res.writeHead(status, {
		'content-type': 'application/json',
		'content-length': Buffer.byteLength(payload)
	});
	res.end(payload);
}
