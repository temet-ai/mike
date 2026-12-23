/**
 * How tall each part of "What the judge did" was when it was last drawn. While a part loads it
 * takes that height, so that what is under it stays where it is when the part arrives.
 */
export type RoomPart =
	'waiting' | 'lessons' | 'directives' | 'repeats' | 'left-out' | 'trend' | 'action-effects';

/**
 * For a browser that has not drawn the page before, in pixels: about as tall as the parts are with
 * a few items each. `waiting` is the panel with the tab the page chose itself, `lessons` and
 * `directives` the same panel with that tab asked for in the URL.
 */
const FIRST_ROOM: Record<RoomPart, number> = {
	waiting: 730,
	lessons: 730,
	directives: 300,
	repeats: 1200,
	'left-out': 500,
	trend: 680,
	'action-effects': 500
};

const LS_KEY = 'mike:improvement-part-rooms:v1';

function loadPersisted(): Partial<Record<string, unknown>> {
	if (typeof localStorage === 'undefined') return {};
	try {
		const parsed: unknown = JSON.parse(localStorage.getItem(LS_KEY) ?? '{}');
		return typeof parsed === 'object' && parsed !== null ? { ...parsed } : {};
	} catch {
		return {};
	}
}

export function roomFor(part: RoomPart): number {
	const kept = loadPersisted()[part];
	return typeof kept === 'number' && kept > 0 ? kept : FIRST_ROOM[part];
}

export function keepRoom(part: RoomPart, height: number): void {
	if (typeof localStorage === 'undefined' || height <= 0) return;
	try {
		localStorage.setItem(LS_KEY, JSON.stringify({ ...loadPersisted(), [part]: height }));
	} catch {
		// Storage is unavailable (private mode or full); the next visit starts from FIRST_ROOM.
	}
}
