import { describe, expect, it } from 'vitest';
import { pageCountOf, readListPage } from './listPages';

function listOf(length: number) {
	const all = Array.from({ length }, (_, i) => i + 1);
	return async ({ offset, limit }: { offset: number; limit: number }) => ({
		items: all.slice(offset, offset + limit),
		total: all.length
	});
}

describe('readListPage', () => {
	it('reads the last, shorter page', async () => {
		expect(await readListPage(listOf(23), 3, 10)).toEqual({
			page: 3,
			items: [21, 22, 23],
			total: 23
		});
	});

	it('reads the last page there is when the list became shorter than the page asked for', async () => {
		expect(await readListPage(listOf(20), 3, 10)).toMatchObject({ page: 2, total: 20 });
		expect(await readListPage(listOf(0), 3, 10)).toEqual({ page: 1, items: [], total: 0 });
	});
});

describe('pageCountOf', () => {
	it.each([
		[0, 1],
		[10, 1],
		[11, 2]
	])('gives %i items %i pages of ten', (total, pages) => {
		expect(pageCountOf(total, 10)).toBe(pages);
	});
});
