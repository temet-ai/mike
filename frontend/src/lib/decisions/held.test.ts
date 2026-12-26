import { describe, expect, it } from 'vitest';
import { heldFixture, heldLaterFixture } from './__fixtures__/held';
import { heldGroups, isTooFew, sessionsSoFar } from './held';

describe('held lessons', () => {
	it('puts all draws first and the measures in one order', () => {
		const groups = heldGroups([...heldFixture()].reverse());
		expect(groups.map((g) => [g.scope, g.rows.map((r) => r.measure)])).toEqual([
			['all', ['did_it', 'broke_it', 'did_it_later']],
			['asked by a person', ['did_it']]
		]);
		expect(heldGroups([{ scope: 'all', measure: 'came_up' }])).toEqual([]);
	});

	it('counts the smaller side and claims nothing without a finding', () => {
		const [first] = heldFixture();
		expect(sessionsSoFar(first ?? {})).toBe(4);
		expect(sessionsSoFar({})).toBe(0);
		expect([{}, ...heldLaterFixture()].map(isTooFew)).toEqual([true, false, false]);
	});
});
