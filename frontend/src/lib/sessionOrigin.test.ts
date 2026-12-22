import { describe, expect, it } from 'vitest';
import { fleetWindowHours, launcherName, originParts } from './sessionOrigin';

describe('launcherName', () => {
	it('names a program and says nothing for a person or without a launcher', () => {
		expect(launcherName('temet_work')).toBe('temet-work');
		expect(launcherName('person')).toBeNull();
		expect(launcherName(null)).toBeNull();
	});
});

describe('fleetWindowHours', () => {
	const now = Date.parse('2026-12-22T12:00:00Z');

	it.each([
		['2026-12-22T11:00:00Z', 24],
		['2026-12-21T12:00:00Z', 24],
		['2026-12-21T11:59:00Z', 72],
		['2026-12-18T12:00:00Z', 168],
		['2026-12-01T12:00:00Z', 720],
		['2026-10-01T12:00:00Z', 720]
	])('covers a session last seen %s with %i hours', (lastSeen, hours) => {
		expect(fleetWindowHours(lastSeen, now)).toBe(hours);
	});
});

describe('originParts', () => {
	it('links an issue to GitHub and keeps its stage and role as words', () => {
		expect(
			originParts('temet_work', { issue: 'temet-ai/mike#629', stage: 'review', role: 'reviewer' })
		).toEqual([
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
		expect(originParts('ask_kit', { asker, kit: 'code' })).toEqual([
			{ kind: 'session', text: 'session 683aa521', sessionId: asker },
			{ kind: 'text', text: 'through the code kit' }
		]);
		expect(originParts('mike_fleet', { run_id: 'models-2026', seat: 'code-1' })).toEqual([
			{ kind: 'fleet', text: 'run models-2026' },
			{ kind: 'text', text: 'seat code-1' }
		]);
	});

	it('keeps the run of any other launcher as plain words', () => {
		expect(originParts('mike_job', { job: 'wright_engineer', run_id: '123' })).toEqual([
			{ kind: 'text', text: 'wright engineer' },
			{ kind: 'text', text: 'run 123' }
		]);
		expect(originParts(null, { run_id: '123' })).toEqual([{ kind: 'text', text: 'run 123' }]);
	});

	it('says a known purpose in words and keeps any other', () => {
		expect(originParts('temet_herdr', { purpose: 'label' })).toEqual([
			{ kind: 'text', text: 'labelling an issue' }
		]);
		expect(originParts('temet_herdr', { purpose: 'summary' })).toEqual([
			{ kind: 'text', text: 'summarising an issue' }
		]);
		expect(originParts('temet_herdr', { purpose: 'triage' })).toEqual([
			{ kind: 'text', text: 'triage' }
		]);
	});

	it('shows an issue it cannot place as plain words', () => {
		expect(originParts('temet_work', { issue: 'mike#629' })).toEqual([
			{ kind: 'text', text: 'mike#629' }
		]);
		expect(originParts('person', null)).toEqual([]);
	});
});
