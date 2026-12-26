import { NoAnswerError } from '$lib/api/decisions';

/**
 * Sends an answer. When mike's reply to it got lost, the answer may have been stored all the same, so
 * `findOut` reads the item again: what it says now, or null while the answer is not there. The first
 * failure stands when it is not there and when the item cannot be read either.
 */
export async function sendOrFindOut<T>(
	send: () => Promise<T>,
	findOut: () => Promise<T | null>
): Promise<T> {
	try {
		return await send();
	} catch (err) {
		if (!(err instanceof NoAnswerError)) throw err;
		const found = await findOut().catch(() => null);
		if (found === null) throw err;
		return found;
	}
}
