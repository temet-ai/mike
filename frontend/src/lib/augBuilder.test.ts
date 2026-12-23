// @vitest-environment jsdom
// @vitest-environment-options { "url": "http://mike.test:9990/aug-builder.html" }
import { readFileSync } from 'node:fs';
import path from 'node:path';
import { afterEach, describe, expect, it } from 'vitest';

const PAGE = readFileSync(path.resolve('static/aug-builder.html'), 'utf8');

const OFFLINE = `const fetch = (target) => {
	document.dispatchEvent(new CustomEvent('asked', { detail: target }));
	return Promise.reject(new Error('offline'));
};`;

/** Opens the page with a design saved in the browser, as an imported file leaves it, and
 *  returns the addresses it asks for. */
function openWith(design: unknown): string[] {
	const asked: string[] = [];
	document.addEventListener('asked', (event) => asked.push((event as CustomEvent<string>).detail));
	localStorage.setItem('augbuilder.v1', JSON.stringify(design));
	document.documentElement.innerHTML = PAGE;
	const script = document.createElement('script');
	script.textContent = `{${OFFLINE}${document.querySelector('script')?.textContent ?? ''}}`;
	document.body.append(script);
	return asked;
}

afterEach(() => localStorage.clear());

describe('the augmented-ui builder', () => {
	it('shows a value from a loaded design as text, never as markup', () => {
		const markup = '"><b class="from-the-file"></b>';
		openWith({
			nodes: {
				a: {
					box: { width: markup, padding: markup },
					shadow: { on: true, blur: markup, color: markup, glowOn: true, glowColor: markup }
				}
			}
		});
		expect(document.querySelector('[data-bind="nodes.a.shadow.blur"]')).not.toBeNull();
		expect(document.querySelectorAll('.from-the-file')).toHaveLength(0);
	});

	it('keeps a value from a loaded design inside its own style rule', () => {
		for (const [preset, node] of [
			['scan-down', { fill: { color: 'red,red)} body{display:none' } }],
			['sweep-x', { motion: { easing: 'ease} body{display:none' } }]
		] as const) {
			openWith({
				nodes: { a: { ...node, motion: { ...('motion' in node ? node.motion : {}), preset } } }
			});
			const styles = [...document.querySelectorAll('style')].map((style) => style.textContent);
			expect(styles.some((css) => css?.includes('display:none'))).toBe(true);
			expect(styles.filter((css) => css?.includes('body{display:none'))).toEqual([]);
		}
	});

	it('asks for Storybook and the app on the machine that served the page', () => {
		const asked = openWith({});
		expect(asked).toContain('http://mike.test:6006/index.json');
		expect(asked.filter((target) => target.includes('localhost'))).toEqual([]);
	});

	it('writes an input into the design, also into a field the loaded file leaves out', () => {
		openWith({ nodes: { a: { aug: { regions: { tl: { mixin: 'tl-clip', size: 12 } } } } } });
		const extend = document.querySelector<HTMLInputElement>(
			'input[data-bind="nodes.a.aug.regions.tl.extend1"]'
		);
		if (!extend) throw new Error('the extend field is missing');
		extend.value = '7';
		extend.dispatchEvent(new Event('input', { bubbles: true }));
		expect(document.querySelector('#code')?.textContent).toMatch(/--aug-tl-extend1: ?7px/);
		const width = document.querySelector<HTMLInputElement>(
			'input[type="number"][data-bind="nodes.a.box.width"]'
		);
		if (!width) throw new Error('the width field is missing');
		width.value = '333';
		width.dispatchEvent(new Event('input', { bubbles: true }));
		expect(document.querySelector('#code')?.textContent).toContain('333px');
	});
});
