import { describe, expect, it } from 'vitest';
import { firstLines } from './firstLines';

describe('firstLines', () => {
	it('takes the first line alone when it says enough', () => {
		const first =
			'The guide had not been touched: it still told a visitor to press a button that is gone since March.';
		expect(firstLines(`${first}\n\nThe rest was done.`)).toEqual([first]);
	});

	it('goes on past a line that only announces what follows', () => {
		expect(
			firstLines(
				'Two things were missing.\n\n1. The guide still said **Send** in `arrival.md`, and its pictures showed the old button.\n2. No list.'
			)
		).toEqual([
			'Two things were missing.',
			'The guide still said Send in arrival.md, and its pictures showed the old button.'
		]);
	});

	it('gives every line of a text that is short', () => {
		expect(firstLines('\nLet me look.\n')).toEqual(['Let me look.']);
		expect(firstLines('  \n')).toEqual([]);
	});
});
