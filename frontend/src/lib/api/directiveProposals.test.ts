import { describe, expect, it } from 'vitest';
import { sourceLabel } from './directiveProposals';

describe('directive proposal helpers', () => {
	it('names each source in the operator’s terms', () => {
		expect(sourceLabel('repeated_directive')).toBe('You said this more than once');
		expect(sourceLabel('recurring_pattern')).toBe('recurring pattern');
	});
});
