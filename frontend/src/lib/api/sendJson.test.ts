import { afterEach, describe, expect, it, vi } from 'vitest';
import { ApiError } from '$lib/api';
import { NoAnswerError } from './decisions';
import { sendJson } from './sendJson';

function answers(body: BodyInit | null, status: number): ReturnType<typeof vi.fn> {
	const fetched = vi.fn(async () => new Response(body, { status }));
	vi.stubGlobal('fetch', fetched);
	return fetched;
}

afterEach(() => vi.unstubAllGlobals());

describe('sendJson', () => {
	it('sends a body only when there is one', async () => {
		const fetched = answers('{"id": 7}', 200);
		await expect(sendJson('POST', '/api/x', { together: true })).resolves.toEqual({ id: 7 });
		await sendJson('POST', '/api/x');
		expect(fetched.mock.calls[0]).toEqual([
			'/api/x',
			{
				method: 'POST',
				headers: { accept: 'application/json', 'content-type': 'application/json' },
				body: '{"together":true}'
			}
		]);
		expect(fetched.mock.calls[1]).toEqual([
			'/api/x',
			{ method: 'POST', headers: { accept: 'application/json' } }
		]);
	});

	it('gives a refusal in the words mike used', async () => {
		answers('{"error": "relation is already confirmed"}', 409);
		const refused = sendJson('POST', '/api/x', {});
		await expect(refused).rejects.toBeInstanceOf(ApiError);
		await expect(refused).rejects.toMatchObject({
			message: 'relation is already confirmed',
			status: 409
		});
	});

	it('says that mike does not answer when the request reaches nobody', async () => {
		vi.stubGlobal('fetch', vi.fn().mockRejectedValue(new TypeError('Failed to fetch')));
		await expect(sendJson('POST', '/api/x', {})).rejects.toMatchObject({
			message: 'mike did not answer, so this may not have been saved.'
		});
	});

	it('takes a server error without a sentence for no answer', async () => {
		answers('<html></html>', 502);
		await expect(sendJson('GET', '/api/x')).rejects.toBeInstanceOf(NoAnswerError);
	});

	it('names the request when a refusal has no sentence', async () => {
		answers(null, 404);
		await expect(sendJson('GET', '/api/x')).rejects.toThrow('GET /api/x failed: 404');
	});
});
