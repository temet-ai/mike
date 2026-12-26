import { describe, expect, it } from 'vitest';
import type { Proposal } from '$lib/api/proposals';
import { PROPOSAL_NEW_RULE } from '$lib/test-support/proposalsFixtures';
import { KeptOrder } from './keptOrder';

const listed = (...ids: number[]): Proposal[] =>
	ids.map((lesson_id) => ({ ...PROPOSAL_NEW_RULE, lesson_id }));
const ids = (proposals: Proposal[]): number[] => proposals.map((p) => p.lesson_id);

describe('KeptOrder', () => {
	it('leaves a decided proposal where it was when mike puts it last', () => {
		const order = new KeptOrder();
		order.apply('storefront', listed(4, 7, 9));
		expect(ids(order.apply('storefront', listed(7, 9, 4)))).toEqual([4, 7, 9]);
	});

	it('puts what arrives later at the end and keeps it there', () => {
		const order = new KeptOrder();
		order.apply('storefront', listed(4, 7));
		expect(ids(order.apply('storefront', listed(12, 7, 4)))).toEqual([4, 7, 12]);
		expect(ids(order.apply('storefront', listed(11, 12, 7, 4)))).toEqual([4, 7, 12, 11]);
	});

	it('takes the order as it comes when another list is opened', () => {
		const order = new KeptOrder();
		order.apply('storefront', listed(4, 7));
		order.apply('billing', listed(1));
		expect(ids(order.apply('storefront', listed(7, 4)))).toEqual([7, 4]);
	});
});
