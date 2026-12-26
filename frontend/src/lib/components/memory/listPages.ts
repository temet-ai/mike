/** How many items each list of the memory page shows at a time: fewer of those whose items are tall. */
export const TOPIC_MERGES_PER_PAGE = 5;
export const RELATIONS_PER_PAGE = 5;
export const DIRECTIVES_PER_PAGE = 5;
export const OUTCOMES_PER_PAGE = 10;
export const CANDIDATES_PER_PAGE = 10;
export const DECISIONS_PER_PAGE = 10;

export interface ListPage<T> {
	/** Counted from 1. */
	page: number;
	items: T[];
	total: number;
}

export function pageCountOf(total: number, perPage: number): number {
	return Math.max(1, Math.ceil(total / perPage));
}

/** Reads one page, or the last one there is when the list has become shorter than that. */
export async function readListPage<T>(
	read: (slice: { offset: number; limit: number }) => Promise<{ items: T[]; total: number }>,
	page: number,
	perPage: number
): Promise<ListPage<T>> {
	const { items, total } = await read({ offset: (page - 1) * perPage, limit: perPage });
	const last = pageCountOf(total, perPage);
	if (page > last) return readListPage(read, last, perPage);
	return { page, items, total };
}
