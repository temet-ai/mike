import { describe, expect, it } from 'vitest';

import type { FeatureDto } from '$lib/api/settings';
import { FEATURE_COPY, featureCopy } from './featureCopy';

const feature = (over: Partial<FeatureDto>): FeatureDto => ({
	key: 'sample_toggle',
	enabled: false,
	scope: 'global',
	applies: 'immediate',
	...over
});

describe('featureCopy', () => {
	it('shows what the part says when the page has no entry for its toggle', () => {
		const copy = featureCopy(feature({ label: 'Sample', description: 'Turns the sample on.' }));

		expect(copy).toEqual({ label: 'Sample', description: 'Turns the sample on.' });
	});

	it("says when a part's toggle needs a restart, and nothing when it does not", () => {
		const hint = (applies: string): string | undefined => featureCopy(feature({ applies })).hint;

		expect(hint('live_disable')).toContain('Turning it back on needs a restart.');
		expect(hint('on_restart')).toBe('Applies on the next restart.');
		expect(hint('immediate')).toBeUndefined();
		expect(hint('new_sessions')).toBeUndefined();
	});

	it('prefers the page entry over what the part says', () => {
		const copy = featureCopy(feature({ key: 'reminders', label: 'Other', description: 'Other' }));

		expect(copy).toBe(FEATURE_COPY.reminders);
	});

	it('shows the key of a toggle nobody describes', () => {
		expect(featureCopy(feature({}))).toEqual({ label: 'sample_toggle', description: '' });
	});
});
