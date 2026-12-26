import { readFileSync } from 'node:fs';
import { resolve } from 'node:path';
import { describe, expect, it } from 'vitest';
import { pointsFixture, retiredFixture } from './__fixtures__/points';
import { REGISTRY } from './__fixtures__/registry';
import { QUESTION_OF } from './points';

/** The names mike itself registers, read from its source so that these lists cannot fall behind it. */
const source = readFileSync(
	resolve(import.meta.dirname, '../../../../crates/mike-base/src/llm/decisions/registry.rs'),
	'utf8'
);
const retired = /const RETIRED[^=]*= &\[([^\]]*)\]/.exec(source)?.[1] ?? '';
const names = (text: string, name: RegExp) => [...text.matchAll(name)].map((m) => m[1]).sort();
const REGISTERED = names(source.slice(source.indexOf('const POINTS')), /point!\(\s*"(\w+)"/g);
const RETIRED = names(retired, /"(\w+)"/g);

describe('the names of the points', () => {
	it('are the ones mike registers', () => {
		expect(REGISTERED).toHaveLength(41);
		expect(
			pointsFixture()
				.points.map((p) => p.point)
				.sort()
		).toEqual(REGISTERED);
		expect(Object.keys(REGISTRY).sort()).toEqual(REGISTERED);
		expect(Object.keys(QUESTION_OF).sort()).toEqual(REGISTERED);
	});

	it('are the ones mike has retired', () => {
		expect(RETIRED).toHaveLength(12);
		expect(
			retiredFixture()
				.points.map((p) => p.name)
				.sort()
		).toEqual(RETIRED);
	});
});
