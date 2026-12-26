import { ApiError } from '$lib/api';
import { NoAnswerError, RetiredPointError } from '$lib/api/decisions';

export interface LoadFailure {
	message: string;
	status: number | null;
	retired: boolean;
}

export function failureOf(err: unknown): LoadFailure {
	return {
		// A browser reports a request that reached nobody as a TypeError, in words of its own.
		message:
			err instanceof TypeError
				? 'mike does not answer.'
				: err instanceof Error
					? err.message
					: String(err),
		status: err instanceof ApiError ? err.status : null,
		retired: err instanceof RetiredPointError
	};
}

interface ChangeWords {
	/** Before the reason mike gave: "Could not save the review". */
	failed: string;
	/** mike did not answer, and the change is not there: "The review is not saved." */
	undone: string;
	/** mike did not answer, and cannot be asked either: "the review may not be saved." */
	unsure: string;
}

/**
 * How a change went, for the form that asked for it: null once it is made, else the sentence to show.
 * When mike's answer gets lost, the change may have been made all the same, so `isMade` looks.
 */
export async function outcomeOf(
	change: () => Promise<void>,
	isMade: () => Promise<boolean>,
	words: ChangeWords
): Promise<string | null> {
	try {
		await change();
		return null;
	} catch (err) {
		if (!(err instanceof NoAnswerError)) return `${words.failed}: ${failureOf(err).message}`;
	}
	try {
		return (await isMade()) ? null : `mike did not answer. ${words.undone}`;
	} catch {
		return `mike did not answer, so ${words.unsure}`;
	}
}

/**
 * One answer of the API and how the last try to read it went. An answer already on screen stays
 * there while a new one is on its way and when that one fails; only the newest request counts.
 */
export class Loaded<T> {
	data = $state.raw<T | null>(null);
	failure = $state.raw<LoadFailure | null>(null);
	busy = $state(false);
	#turn = 0;

	/** True once this request's own answer is in place. */
	async load(read: () => Promise<T>): Promise<boolean> {
		const turn = ++this.#turn;
		this.busy = true;
		try {
			const data = await read();
			if (turn !== this.#turn) return false;
			this.data = data;
			this.failure = null;
			return true;
		} catch (err) {
			if (turn === this.#turn) this.failure = failureOf(err);
			return false;
		} finally {
			if (turn === this.#turn) this.busy = false;
		}
	}

	clear(): void {
		this.#turn += 1;
		this.data = null;
		this.failure = null;
		this.busy = false;
	}
}
