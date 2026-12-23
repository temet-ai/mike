import { describe, expect, it, vi } from 'vitest';
import { LoadedPart } from './loadedPart.svelte';

function deferred<T>() {
	let resolve!: (value: T) => void;
	let reject!: (reason: unknown) => void;
	const promise = new Promise<T>((yes, no) => {
		resolve = yes;
		reject = no;
	});
	return { promise, resolve, reject };
}

const settle = () => new Promise((resolve) => setTimeout(resolve, 0));

describe('LoadedPart', () => {
	it('is loading until its first answer, then has its value', async () => {
		const first = deferred<string>();
		const part = new LoadedPart(first.promise, vi.fn());
		expect([part.loading, part.arrived]).toEqual([true, false]);

		first.resolve('drawn');
		await settle();
		expect([part.loading, part.arrived, part.value, part.error]).toEqual([
			false,
			true,
			'drawn',
			null
		]);
	});

	it('keeps the words of a failure and loads again on reload', async () => {
		const again = deferred<string>();
		const part = new LoadedPart(Promise.reject(new Error('no answer')), () => again.promise);
		await settle();
		expect([part.loading, part.arrived, part.error]).toEqual([false, false, 'no answer']);

		const reloaded = part.reload();
		expect([part.loading, part.error]).toEqual([true, null]);
		again.resolve('drawn');
		await reloaded;
		expect([part.arrived, part.value]).toEqual([true, 'drawn']);
	});

	it('keeps the value it has while a reload runs', async () => {
		const again = deferred<string>();
		const part = new LoadedPart(Promise.resolve('old'), () => again.promise);
		await settle();

		const reloaded = part.reload();
		expect([part.loading, part.arrived, part.value]).toEqual([false, true, 'old']);
		again.resolve('new');
		await reloaded;
		expect(part.value).toBe('new');
	});

	it('drops an answer that a later reload has overtaken', async () => {
		const slow = deferred<string>();
		const part = new LoadedPart(slow.promise, async () => 'new');
		await part.reload();
		slow.reject(new Error('too late'));
		await settle();
		expect([part.value, part.error]).toEqual(['new', null]);
	});
});
