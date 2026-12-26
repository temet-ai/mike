import type { RecordLine, RecordPage } from '$lib/api/decisions';
import { failureOf, type LoadFailure } from './loaded.svelte';

type Read = (before: number | undefined) => Promise<RecordPage>;

/**
 * The decisions of one point, page by page. A refresh repaints the rows on screen and counts the
 * newer ones; they come into the list only when the reader asks for them.
 */
export class RecordPages {
	/** Null until the first answer. */
	lines = $state.raw<RecordLine[] | null>(null);
	newer = $state(0);
	failure = $state.raw<LoadFailure | null>(null);
	busy = $state(false);
	loadingMore = $state(false);
	#next = $state<number | null>(null);
	#fresh: RecordPage | null = null;
	#read: Read | null = null;
	#turn = 0;

	get hasMore(): boolean {
		return this.#next !== null;
	}

	/** Starts a list over: another point, window or filter. */
	async open(read: Read): Promise<void> {
		this.#read = read;
		const page = await this.#ask(undefined, 'busy');
		if (page === null) return;
		this.#start(page);
	}

	/** Reads the newest page again without moving a row. */
	async refresh(): Promise<void> {
		if (this.#read === null || this.busy || this.loadingMore) return;
		if (this.lines === null) return this.open(this.#read);
		const page = await this.#ask(undefined, null);
		if (page === null || this.lines === null) return;
		this.lines = this.lines.map((line) => page.records.find((r) => r.id === line.id) ?? line);
		const newest = this.lines[0]?.id ?? 0;
		this.newer = page.records.filter((line) => line.id > newest).length;
		this.#fresh = page;
	}

	showNewer(): void {
		if (this.#fresh !== null) this.#start(this.#fresh);
	}

	async more(): Promise<void> {
		if (this.#next === null || this.loadingMore) return;
		const page = await this.#ask(this.#next, 'loadingMore');
		if (page === null || this.lines === null) return;
		const last = this.lines.at(-1)?.id ?? Infinity;
		this.lines = [...this.lines, ...page.records.filter((line) => line.id < last)];
		this.#next = page.next_before ?? null;
	}

	clear(): void {
		this.#turn += 1;
		this.#read = null;
		this.#fresh = null;
		this.#next = null;
		this.lines = null;
		this.newer = 0;
		this.failure = null;
		this.busy = false;
		this.loadingMore = false;
	}

	#start(page: RecordPage): void {
		this.lines = page.records;
		this.#next = page.next_before ?? null;
		this.#fresh = null;
		this.newer = 0;
	}

	async #ask(
		before: number | undefined,
		flag: 'busy' | 'loadingMore' | null
	): Promise<RecordPage | null> {
		const read = this.#read;
		if (read === null) return null;
		const turn = ++this.#turn;
		if (flag === 'busy') this.loadingMore = false;
		if (flag !== null) this[flag] = true;
		try {
			const page = await read(before);
			if (turn !== this.#turn) return null;
			this.failure = null;
			return page;
		} catch (err) {
			if (turn === this.#turn) this.failure = failureOf(err);
			return null;
		} finally {
			if (turn === this.#turn && flag !== null) this[flag] = false;
		}
	}
}
