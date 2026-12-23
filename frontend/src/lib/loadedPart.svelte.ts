/**
 * One part of a page that loads by itself. It is loading until its first answer, then it has a
 * value or an error, and `reload` asks again. An answer that a later `reload` has overtaken is
 * dropped. `value` stays while a reload runs, so what is on the page is not taken away for it.
 */
export class LoadedPart<T> {
	value = $state.raw<T | null>(null);
	error = $state.raw<string | null>(null);

	readonly #ask: () => Promise<T>;
	#latest = 0;

	constructor(first: Promise<T>, ask: () => Promise<T>) {
		this.#ask = ask;
		void this.#take(first);
	}

	get loading(): boolean {
		return this.value === null && this.error === null;
	}

	get arrived(): boolean {
		return this.value !== null && this.error === null;
	}

	reload = (): Promise<void> => this.#take(this.#ask());

	async #take(answer: Promise<T>): Promise<void> {
		const mine = ++this.#latest;
		this.error = null;
		try {
			const value = await answer;
			if (mine === this.#latest) this.value = value;
		} catch (e) {
			if (mine === this.#latest) this.error = e instanceof Error ? e.message : String(e);
		}
	}
}
