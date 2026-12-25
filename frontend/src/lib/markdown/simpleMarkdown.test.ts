import { describe, expect, it } from 'vitest';
import { parseSimpleMarkdown, plainPreview } from './simpleMarkdown';

describe('parseSimpleMarkdown', () => {
	it('parses a heading', () => {
		const blocks = parseSimpleMarkdown('## Template to follow exactly');
		expect(blocks).toEqual([
			{
				kind: 'heading',
				level: 2,
				segments: [{ text: 'Template to follow exactly', bold: false, code: false, href: null }]
			}
		]);
	});

	it('parses an ordered list item with inline bold', () => {
		const blocks = parseSimpleMarkdown('1. **Interactive pair.** Find the request.');
		expect(blocks).toEqual([
			{
				kind: 'ordered',
				marker: '1.',
				segments: [
					{ text: 'Interactive pair.', bold: true, code: false, href: null },
					{ text: ' Find the request.', bold: false, code: false, href: null }
				]
			}
		]);
	});

	it('makes bold text bold when it holds a single asterisk', () => {
		expect(parseSimpleMarkdown('**Every *short* list** was old.')).toEqual([
			{
				kind: 'paragraph',
				segments: [
					{ text: 'Every *short* list', bold: true, code: false, href: null },
					{ text: ' was old.', bold: false, code: false, href: null }
				]
			}
		]);
		expect(plainPreview('**Every *short* list** was old.')).toBe('Every *short* list was old.');
	});

	it('parses a bullet list item', () => {
		const blocks = parseSimpleMarkdown('- report.md');
		expect(blocks).toEqual([
			{ kind: 'bullet', segments: [{ text: 'report.md', bold: false, code: false, href: null }] }
		]);
	});

	it('parses inline code as a distinct segment', () => {
		const blocks = parseSimpleMarkdown('Read `report.md` in full.');
		expect(blocks).toEqual([
			{
				kind: 'paragraph',
				segments: [
					{ text: 'Read ', bold: false, code: false, href: null },
					{ text: 'report.md', bold: false, code: true, href: null },
					{ text: ' in full.', bold: false, code: false, href: null }
				]
			}
		]);
	});

	it.each([
		['`needs `slug`` refusal', 'needs `slug`', ' refusal'],
		[
			'`checkpoint: <error>needs `tldr`</error>`: 4 failures',
			'checkpoint: <error>needs `tldr`</error>',
			': 4 failures'
		]
	])(
		'keeps a quoted message that has code of its own as one code span: %s',
		(quoted, code, rest) => {
			const [block] = parseSimpleMarkdown(`An earlier ${quoted}. The tool named \`mcp__%\` ran.`);

			expect(block).toEqual({
				kind: 'paragraph',
				segments: [
					{ text: 'An earlier ', bold: false, code: false, href: null },
					{ text: code, bold: false, code: true, href: null },
					{ text: `${rest}. The tool named `, bold: false, code: false, href: null },
					{ text: 'mcp__%', bold: false, code: true, href: null },
					{ text: ' ran.', bold: false, code: false, href: null }
				]
			});
		}
	);

	it('collects a fenced code block verbatim, without stripping content', () => {
		const blocks = parseSimpleMarkdown('```\nline one\nline two\n```');
		expect(blocks).toEqual([{ kind: 'code', text: 'line one\nline two' }]);
	});

	it('skips blank lines between blocks', () => {
		const blocks = parseSimpleMarkdown('one\n\ntwo');
		expect(blocks).toHaveLength(2);
	});

	it('never drops or truncates plain paragraph text', () => {
		const long = 'x'.repeat(5000);
		const blocks = parseSimpleMarkdown(long);
		expect(blocks).toEqual([
			{ kind: 'paragraph', segments: [{ text: long, bold: false, code: false, href: null }] }
		]);
	});

	it('parses a markdown link as a distinct href-carrying segment', () => {
		const blocks = parseSimpleMarkdown('See [the docs](https://example.com/docs) for more.');
		expect(blocks).toEqual([
			{
				kind: 'paragraph',
				segments: [
					{ text: 'See ', bold: false, code: false, href: null },
					{ text: 'the docs', bold: false, code: false, href: 'https://example.com/docs' },
					{ text: ' for more.', bold: false, code: false, href: null }
				]
			}
		]);
	});

	it('keeps a link with an unsafe or relative target as literal text', () => {
		for (const source of [
			'[click](javascript:alert(1))',
			'[x](data:text/html,hi)',
			'[rel](/filter)'
		]) {
			expect(parseSimpleMarkdown(source)).toEqual([
				{ kind: 'paragraph', segments: [{ text: source, bold: false, code: false, href: null }] }
			]);
		}
	});

	it('does not parse a link inside a code span as a link', () => {
		const blocks = parseSimpleMarkdown('`[not a link](x)`');
		expect(blocks).toEqual([
			{
				kind: 'paragraph',
				segments: [{ text: '[not a link](x)', bold: false, code: true, href: null }]
			}
		]);
	});

	it('does not throw on an unclosed fence mid-stream, and keeps the partial content as a code block (a streamed assistant reply can arrive with an in-progress ``` fence before the closing fence has streamed in yet)', () => {
		const partial = 'Here is a snippet:\n```js\nconst x = 1;\nfunction f() {';
		expect(() => parseSimpleMarkdown(partial)).not.toThrow();
		const blocks = parseSimpleMarkdown(partial);
		expect(blocks).toEqual([
			{
				kind: 'paragraph',
				segments: [{ text: 'Here is a snippet:', bold: false, code: false, href: null }]
			},
			{ kind: 'code', text: 'const x = 1;\nfunction f() {' }
		]);
	});
});

describe('text made of many unfinished links', () => {
	it('is read at once and shown as it was written', () => {
		const text = '[a]('.repeat(40_000);
		const started = performance.now();
		expect(plainPreview(text)).toBe(text);
		expect(parseSimpleMarkdown(text)).toEqual([
			{ kind: 'paragraph', segments: [{ text, bold: false, code: false, href: null }] }
		]);
		expect(performance.now() - started).toBeLessThan(500);
	});

	it('keeps a link whose target holds square brackets', () => {
		expect(plainPreview('Changed [+page.svelte](src/routes/agents/[agentId]/+page.svelte)')).toBe(
			'Changed +page.svelte'
		);
		const href = 'https://x.test/issues?filter[state]=open';
		expect(parseSimpleMarkdown(`See [open bugs](${href})`)).toEqual([
			{
				kind: 'paragraph',
				segments: [
					{ text: 'See ', bold: false, code: false, href: null },
					{ text: 'open bugs', bold: false, code: false, href }
				]
			}
		]);
	});

	it('leaves the bracket before a link as text', () => {
		expect(plainPreview('see [a [guide](https://x.test/a)')).toBe('see [a guide');
	});
});

describe('a long run of asterisks', () => {
	it('is read at once and shown as it was written', () => {
		const text = '*'.repeat(200_000);
		const started = performance.now();
		expect(parseSimpleMarkdown(text)).toEqual([
			{ kind: 'paragraph', segments: [{ text, bold: false, code: false, href: null }] }
		]);
		expect(performance.now() - started).toBeLessThan(500);
	});
});

describe('text made of long runs of blanks', () => {
	it('is read at once', () => {
		const started = performance.now();
		expect(plainPreview(`a${'\n'.repeat(100_000)}b`)).toBe('a b');
		const blanks = ' '.repeat(100_000);
		for (const mark of ['-', '1.', '##']) {
			expect(parseSimpleMarkdown(`${mark}${blanks}x\r`)).toHaveLength(1);
		}
		expect(performance.now() - started).toBeLessThan(500);
	});

	it('leaves out the marks of a list after blank lines', () => {
		expect(plainPreview('Steps:\n\n  - one\n\n  2. two')).toBe('Steps: one two');
	});
});

describe('plainPreview', () => {
	it('drops markdown marks and keeps the words on one line', () => {
		expect(plainPreview('**The fix:** call `serve` now\n- then [read](https://x.test) it')).toBe(
			'The fix: call serve now then read it'
		);
	});

	it('drops XML-style tags a model wrote around its text', () => {
		expect(plainPreview('<analysis>\nThe brief came from mike.</analysis> Next step')).toBe(
			'The brief came from mike. Next step'
		);
	});
});
