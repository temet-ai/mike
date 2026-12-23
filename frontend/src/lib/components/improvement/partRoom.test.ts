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
		const firstRoom = roomFor('trend');
		expect(firstRoom).toBeGreaterThan(0);

		keepRoom('trend', 829.5);
		keepRoom('repeats', 3221);
		expect([roomFor('trend'), roomFor('repeats')]).toEqual([829.5, 3221]);
		expect(roomFor('left-out')).toBeGreaterThan(0);
	});

	it('does not keep a height of nothing', () => {
		keepRoom('trend', 829.5);
		keepRoom('trend', 0);
		expect(roomFor('trend')).toBe(829.5);
	});

	it.each(['not json', 'null', '[]', '{"trend":"tall"}'])('reads %s as nothing kept', (kept) => {
		const firstRoom = roomFor('trend');
		localStorage.setItem(KEY, kept);
		expect(roomFor('trend')).toBe(firstRoom);
	});
});
