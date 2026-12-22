import { describe, expect, it } from 'vitest';
import { roleTokens } from './roleTokens';

describe('roleTokens', () => {
	it('reports role unknown for a coordinator with dispatches but no declared role', () => {
		const tokens = roleTokens(null);
		expect(tokens.label).toBe('role unknown');
	});

	it('uses the declared role when there is one', () => {
		expect(roleTokens('coordinator').label).toBe('coordinator');
	});

	it('gives the unknown case the muted tokens, never a hashed identity slot', () => {
		const unknown = roleTokens(null);
		const declared = roleTokens('rust-developer');
		expect(unknown.fg).toBe('var(--status-muted-fg)');
		expect(declared.fg).not.toBe(unknown.fg);
	});
});
