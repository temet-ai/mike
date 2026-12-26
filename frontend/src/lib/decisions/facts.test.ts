import { describe, expect, it } from 'vitest';
import { factBlocks, wordList } from './facts';

describe('wordList', () => {
	it('takes names, and nothing that has to be shown as stored', () => {
		expect(wordList(['a-topic', 'another one'])).toEqual(['a-topic', 'another one']);
		for (const other of [
			[],
			['a', ''],
			['a', 2],
			['two\nlines'],
			['x'.repeat(61)],
			'a',
			{ a: 'b' }
		])
			expect(wordList(other)).toBeNull();
	});
});

describe('factBlocks', () => {
	it('lays a list of messages out by id, time and text, and leaves nothing out', () => {
		const body = 'It works now.\n\nOne thing is left.';
		expect(
			factBlocks([
				{ id: 'm1', queued_at: '2026-12-26T08:58:40.246601+00:00', body, urgent: true },
				{ id: 'm2', body: 'Yes.', to: { name: 'worker-2' } }
			])
		).toEqual([
			{
				name: 'm1',
				times: [{ key: 'queued_at', value: '2026-12-26T08:58:40.246601+00:00' }],
				notes: [{ key: 'urgent', value: 'true' }],
				texts: [{ key: 'body', value: body }],
				rest: []
			},
			{
				name: 'm2',
				times: [],
				notes: [],
				texts: [{ key: 'body', value: 'Yes.' }],
				rest: [{ key: 'to', value: { name: 'worker-2' } }]
			}
		]);
	});

	it('names the things of a map by their keys, and keeps an id of their own', () => {
		expect(factBlocks({ 12: { id: 'x', kind: 'warning', text: 'Mind the step.' } })).toEqual([
			{
				name: '12',
				times: [],
				notes: [
					{ key: 'id', value: 'x' },
					{ key: 'kind', value: 'warning' }
				],
				texts: [{ key: 'text', value: 'Mind the step.' }],
				rest: []
			}
		]);
		expect(factBlocks({ m1: 'First.', m2: 'Second.' })?.map((b) => [b.name, b.texts])).toEqual([
			['m1', [{ key: 'text', value: 'First.' }]],
			['m2', [{ key: 'text', value: 'Second.' }]]
		]);
	});

	it('takes a single thing as one block and gives up on anything else', () => {
		expect(factBlocks({ branch: 'main', files: 3 })).toHaveLength(1);
		expect([factBlocks([1, 2]), factBlocks([]), factBlocks({}), factBlocks('text')]).toEqual([
			null,
			null,
			null,
			null
		]);
	});
});
