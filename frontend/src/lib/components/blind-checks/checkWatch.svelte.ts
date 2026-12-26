import {
	getBlindState,
	getOpenBlindChecks,
	openBlindCheck,
	type BlindCheck,
	type BlindState
} from '$lib/api/blindChecks';
import { failureOf, type LoadFailure } from '$lib/decisions/loaded.svelte';

export const EVERY_MS = 5_000;
/** A stored answer can still be taken back by a different reply, until mike's answer was shown. */
export const STORED_EVERY_MS = 15_000;
/** One lost read is no news: the next one follows in seconds. */
const MISSES_SHOWN = 2;

const isVisible = () => document.visibilityState === 'visible';

/**
 * One check on its page. It is opened once the page can be seen, because that starts its clock, and its
 * state is then read until nothing more can come. The facts are held here and nowhere else.
 */
export class CheckWatch {
	check = $state.raw<BlindCheck | null>(null);
	state = $state.raw<BlindState | null>(null);
	/** Why the check could not be opened. */
	refused = $state.raw<LoadFailure | null>(null);
	/** This mike has no blind checks at all. */
	routesMissing = $state(false);
	#misses = $state(0);
	#missed = $state.raw<LoadFailure | null>(null);
	/** Why the state cannot be read, once that has lasted. */
	readonly unread = $derived(
		this.#misses >= MISSES_SHOWN || (this.#misses > 0 && this.state === null) ? this.#missed : null
	);
	#open: () => void = () => {};

	retry(): void {
		this.refused = null;
		this.#open();
	}

	/** Shows this check from now on. Returns the way to stop. */
	follow(key: string): () => void {
		let over = false;
		let opening = false;
		let turn = 0;
		let timer: ReturnType<typeof setTimeout> | undefined;
		this.check = null;
		this.state = null;
		this.refused = null;
		this.routesMissing = false;
		this.#misses = 0;

		const isLive = () =>
			this.#misses > 0 ||
			this.state === null ||
			this.state.state === 'waiting' ||
			this.state.state === 'unknown';
		const isStored = () => this.state?.state === 'stored';

		const read = async (): Promise<void> => {
			clearTimeout(timer);
			const mine = ++turn;
			try {
				const state = await getBlindState(key);
				if (over || mine !== turn) return;
				this.state = state;
				this.#misses = 0;
			} catch (err) {
				if (over || mine !== turn) return;
				this.#missed = failureOf(err);
				this.#misses += 1;
			}
			if (!isVisible()) return;
			if (isLive()) timer = setTimeout(() => void read(), EVERY_MS);
			else if (isStored()) timer = setTimeout(() => void read(), STORED_EVERY_MS);
		};

		const open = async (): Promise<void> => {
			if (over || opening || !isVisible()) return;
			opening = true;
			try {
				const check = await openBlindCheck(key);
				if (over) return;
				this.check = check;
				if (isVisible()) void read();
			} catch (err) {
				const failure = failureOf(err);
				const missing =
					failure.status === 404 &&
					(await getOpenBlindChecks().then(
						() => false,
						(other) => failureOf(other).status === 404
					));
				if (over) return;
				this.routesMissing = missing;
				this.refused = failure;
			} finally {
				opening = false;
			}
		};

		const seen = () => {
			if (!isVisible()) clearTimeout(timer);
			else if (this.check !== null) void read();
			else if (this.refused === null) void open();
		};

		this.#open = () => void open();
		document.addEventListener('visibilitychange', seen);
		void open();
		return () => {
			over = true;
			clearTimeout(timer);
			document.removeEventListener('visibilitychange', seen);
		};
	}
}
