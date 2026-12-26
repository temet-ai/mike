import { describe, expect, it } from 'vitest';
import type { RecordPage } from '$lib/api/decisions';
import { recordLine } from './__fixtures__/records';
import { RecordPages } from './recordPages.svelte';

const pageOf = (ids: number[], next: number | null = null, applied = 'chosen'): RecordPage => ({
	records: ids.map((id) => recordLine(id, { applied })),
	next_before: next
});

describe('RecordPages', () => {
	it('repaints on a refresh, counts what is newer and adds it only when asked', async () => {
		let newest = pageOf([9, 8, 7], 7);
		const pages = new RecordPages();
		await pages.open(async (before) => (before === undefined ? newest : pageOf([6, 5])));
		await pages.more();
		const ids = () => pages.lines?.map((line) => line.id);
		expect(ids()).toEqual([9, 8, 7, 6, 5]);
		expect(pages.hasMore).toBe(false);

		newest = pageOf([11, 10, 9], 9, 'held');
		await pages.refresh();
		expect(ids()).toEqual([9, 8, 7, 6, 5]);
		expect(pages.lines?.[0]?.applied).toBe('held');
		expect(pages.newer).toBe(2);

		pages.showNewer();
		expect(ids()).toEqual([11, 10, 9]);
		expect(pages.newer).toBe(0);
		expect(pages.hasMore).toBe(true);
	});

	it('keeps the rows when a read fails, and ignores an answer that comes too late', async () => {
		const pages = new RecordPages();
		await pages.open(async () => pageOf([3], 3));
		let answer = (_: RecordPage): void => {};
		const slow = pages.open(() => new Promise((resolve) => (answer = resolve)));
		await pages.open(async () => pageOf([4], 4));
		answer(pageOf([1]));
		await slow;
		expect(pages.lines?.map((line) => line.id)).toEqual([4]);

		await pages.open(async (before) => {
			if (before !== undefined) throw new Error('gone');
			return pageOf([4], 4);
		});
		await pages.more();
		expect(pages.lines?.map((line) => line.id)).toEqual([4]);
		expect(pages.failure?.message).toBe('gone');
		expect(pages.loadingMore).toBe(false);
	});
});
