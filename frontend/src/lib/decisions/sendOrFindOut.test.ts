import { describe, expect, it, vi } from 'vitest';
import { ApiError } from '$lib/api';
import { NoAnswerError } from '$lib/api/decisions';
import { sendOrFindOut } from './sendOrFindOut';

const lost = new NoAnswerError('POST', '/api/lessons/1/approve');

describe('sendOrFindOut', () => {
	it('gives what was sent back, and reads nothing', async () => {
		const findOut = vi.fn();
		await expect(sendOrFindOut(async () => 'stored', findOut)).resolves.toBe('stored');
		expect(findOut).not.toHaveBeenCalled();
	});

	it('gives what the item says now when the reply got lost', async () => {
		const send = () => Promise.reject(lost);
		await expect(sendOrFindOut<string>(send, async () => 'found')).resolves.toBe('found');
	});

	it('keeps the first failure while the item is undecided or cannot be read', async () => {
		const send = () => Promise.reject(lost);
		await expect(sendOrFindOut<string>(send, async () => null)).rejects.toBe(lost);
		await expect(sendOrFindOut(send, () => Promise.reject(new Error('locked')))).rejects.toBe(lost);
	});

	it('does not look when mike refused', async () => {
		const refused = new ApiError('already decided', 409, '/api/lessons/1/approve');
		const findOut = vi.fn();
		await expect(sendOrFindOut(() => Promise.reject(refused), findOut)).rejects.toBe(refused);
		expect(findOut).not.toHaveBeenCalled();
	});
});
