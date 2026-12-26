import type { FleetSeatWait } from '../types';

export const NOW = Date.parse('2026-12-26T16:00:00Z');

export const OPEN_TIME: FleetSeatWait = {
	condition: '00000000-0000-4000-8000-000000000001',
	state: 'armed',
	kind: 'time',
	waits_for: 'a set time',
	not_before: '2026-12-26T16:20:00Z',
	deadline: null
};

export const OPEN_TURN: FleetSeatWait = {
	condition: '00000000-0000-4000-8000-000000000002',
	state: 'armed',
	kind: 'session_turn_ended',
	waits_for: 'the end of a turn of rust-T2',
	not_before: '2026-12-26T15:40:00Z',
	deadline: '2026-12-26T17:00:00Z'
};

export const OPEN_WORDS: FleetSeatWait = {
	condition: '00000000-0000-4000-8000-000000000003',
	state: 'armed',
	kind: 'words',
	waits_for: 'rust-T2: the parser builds and its tests pass on the pushed commit',
	not_before: '2026-12-26T15:30:00Z',
	deadline: '2026-12-26T18:30:00Z',
	last_verdict: {
		answer: 'not_yet',
		reason: 'The build passed, but two parser tests still fail in its last turn.',
		at: '2026-12-26T15:52:00Z'
	}
};

export const ENDED_WORDS: FleetSeatWait = {
	...OPEN_WORDS,
	condition: '00000000-0000-4000-8000-000000000004',
	state: 'fired',
	waits_for: 'rust-T3: the schema is on main',
	last_verdict: {
		answer: 'holds',
		reason: 'Its last turn says the schema was merged as commit 3f9c2a7.',
		at: '2026-12-26T15:58:00Z'
	}
};
