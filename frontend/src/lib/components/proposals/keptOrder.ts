import type { Proposal } from '$lib/api/proposals';

/**
 * Holds the order a list was first shown in. mike puts decided proposals last, so the answer read
 * after a decision would move the row just decided. Another `list` (a project and an order) starts
 * anew; a proposal that arrives later goes to the end.
 */
export class KeptOrder {
	#list: string | null = null;
	#places = new Map<number, number>();

	apply(list: string, proposals: readonly Proposal[]): Proposal[] {
		if (list !== this.#list) {
			this.#list = list;
			this.#places = new Map();
		}
		for (const { lesson_id: id } of proposals) {
			if (!this.#places.has(id)) this.#places.set(id, this.#places.size);
		}
		const placeOf = (p: Proposal): number => this.#places.get(p.lesson_id) ?? 0;
		return [...proposals].sort((a, b) => placeOf(a) - placeOf(b));
	}
}
