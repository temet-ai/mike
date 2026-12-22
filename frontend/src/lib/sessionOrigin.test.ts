import { describe, expect, it } from 'vitest';
import { launcherName, originParts } from './sessionOrigin';

describe('launcherName', () => {
	it('names a known launcher and says nothing without one', () => {
		expect(launcherName('temet_work')).toBe('temet-work');
		expect(launcherName('person')).toBe('a person');
		expect(launcherName(null)).toBeNull();
	});
});

describe('originParts', () => {
	it('links an issue to GitHub and keeps its stage and role as words', () => {
		expect(originParts({ issue: 'temet-ai/mike#629', stage: 'review', role: 'reviewer' })).toEqual([
			{
				kind: 'issue',
				text: 'mike#629',
				href: 'https://github.com/temet-ai/mike/issues/629'
			},
			{ kind: 'text', text: 'review' },
			{ kind: 'text', text: '(reviewer)' }
		]);
	});

	it('leads an asker to its session and a run to the fleet', () => {
		const asker = '683aa521-0000-4000-8000-000000000001';
		expect(originParts({ asker, kit: 'code' })).toEqual([
			{ kind: 'session', text: 'session 683aa521', sessionId: asker },
			{ kind: 'text', text: 'through code' }
		]);
		expect(originParts({ run_id: 'models-2026', seat: 'code-1' })).toEqual([
			{ kind: 'fleet', text: 'run models-2026' },
			{ kind: 'text', text: 'seat code-1' }
		]);
	});

	it('shows an issue it cannot place as plain words', () => {
		expect(originParts({ issue: 'mike#629' })).toEqual([{ kind: 'text', text: 'mike#629' }]);
		expect(originParts(null)).toEqual([]);
	});
});
