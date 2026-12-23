/**
 * How tall each part of "What the judge did" was when it was last drawn. While a part loads it
 * takes that height, so that what is under it stays where it is when the part arrives.
 */
export type RoomPart =
	'waiting' | 'lessons' | 'directives' | 'repeats' | 'left-out' | 'trend' | 'action-effects';

/** The page has two columns when it is wide enough, and a part is not as tall in both layouts. */
export type Columns = 1 | 2;

/**
 * For a browser that has not drawn the page before, in pixels: about as tall as the parts are with
 * a few items each. `waiting` is the panel with the tab the page chose itself, `lessons` and
 * `directives` the same panel with that tab asked for in the URL.
 */
const FIRST_ROOM: Record<RoomPart, Record<Columns, number>> = {
	waiting: { 1: 730, 2: 730 },
	lessons: { 1: 730, 2: 730 },
	directives: { 1: 300, 2: 300 },
	repeats: { 1: 1200, 2: 1200 },
	'left-out': { 1: 500, 2: 500 },
	trend: { 1: 520, 2: 760 },
	'action-effects': { 1: 500, 2: 640 }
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

function keyOf(part: RoomPart, columns: Columns): string {
	return `${part}/${columns}`;
}

/** The panel's own height is a better guess than a built-in one for a tab picked for the first time. */
const NEXT_BEST: Partial<Record<RoomPart, RoomPart>> = {
	lessons: 'waiting',
	directives: 'waiting'
};

export function roomFor(part: RoomPart, columns: Columns): number {
	const persisted = loadPersisted();
	for (const from of [part, NEXT_BEST[part]]) {
		const kept = from === undefined ? undefined : persisted[keyOf(from, columns)];
		if (typeof kept === 'number' && kept > 0) return kept;
	}
	return FIRST_ROOM[part][columns];
}

export function keepRoom(part: RoomPart, columns: Columns, height: number): void {
	if (typeof localStorage === 'undefined' || height <= 0) return;
	try {
		localStorage.setItem(
			LS_KEY,
			JSON.stringify({ ...loadPersisted(), [keyOf(part, columns)]: height })
		);
	} catch {
		// Storage is unavailable (private mode or full); the next visit starts from FIRST_ROOM.
	}
}
