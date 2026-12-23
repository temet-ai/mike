// @vitest-environment jsdom
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { keepRoom, roomFor } from './partRoom';

const KEY = 'mike:improvement-part-rooms:v1';

beforeEach(() => {
	const kept = new Map<string, string>();
	vi.stubGlobal('localStorage', {
		getItem: (key: string) => kept.get(key) ?? null,
		setItem: (key: string, value: string) => void kept.set(key, value)
	});
});

afterEach(() => vi.unstubAllGlobals());

describe('partRoom', () => {
	it('gives each part the height it was last drawn with, and its first room before that', () => {
		const firstRoom = roomFor('trend', 1);
		expect(firstRoom).toBeGreaterThan(0);

		keepRoom('trend', 1, 829.5);
		keepRoom('repeats', 1, 3221);
		expect([roomFor('trend', 1), roomFor('repeats', 1)]).toEqual([829.5, 3221]);
		expect(roomFor('left-out', 1)).toBeGreaterThan(0);
	});

	it('keeps the height of one column apart from that of two', () => {
		const oneColumn = roomFor('trend', 1);
		keepRoom('trend', 2, 829);
		expect([roomFor('trend', 1), roomFor('trend', 2)]).toEqual([oneColumn, 829]);
	});

	it('starts a tab picked for the first time from the height of the panel', () => {
		keepRoom('waiting', 1, 3090);
		expect([roomFor('directives', 1), roomFor('lessons', 1)]).toEqual([3090, 3090]);
		keepRoom('lessons', 1, 1354);
		expect([roomFor('directives', 1), roomFor('lessons', 1)]).toEqual([3090, 1354]);
	});

	it('does not keep a height of nothing', () => {
		keepRoom('trend', 1, 829.5);
		keepRoom('trend', 1, 0);
		expect(roomFor('trend', 1)).toBe(829.5);
	});

	it.each(['not json', 'null', '[]', '{"trend/1":"tall"}'])('reads %s as nothing kept', (kept) => {
		const firstRoom = roomFor('trend', 1);
		localStorage.setItem(KEY, kept);
		expect(roomFor('trend', 1)).toBe(firstRoom);
	});
});
