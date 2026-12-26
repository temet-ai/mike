import { describe, expect, it } from 'vitest';
import type { TopicMerge, TopicMergeLesson } from '$lib/api/lessonFiling';
import {
	answersOf,
	betweenTopics,
	cutOffLine,
	decidedSentence,
	emptySide,
	factsLine,
	latestRows,
	lessonsBySide,
	resultSentence,
	rowsOfView,
	sideName,
	sidesDrawn,
	statusAfter,
	topicMergeViewOf
} from './topicMergeWords';

const DECIDED = new Date(new Date().getFullYear(), 11, 12, 14, 2).toISOString();
const NOW = Date.parse('2026-12-26T12:00:00Z');

function pair(over: Partial<TopicMerge> = {}): TopicMerge {
	return {
		id: 1,
		project_id: 3,
		from_topic: 'kiln-firing',
		to_topic: 'kiln-firings',
		status: 'suggested',
		found_by: 'shared_words',
		probability: 0.82,
		lessons: 0,
		decided_by: 'mike',
		created_at: '2026-12-23T12:00:00Z',
		decided_at: DECIDED,
		project_path: '/work/pottery',
		from_lessons: 2,
		to_lessons: 5,
		...over
	};
}

function lesson(over: Partial<TopicMergeLesson>): TopicMergeLesson {
	return {
		id: 1,
		topic: 'kiln-firing',
		kind: 'convention',
		text: 'Let the kiln cool first.',
		created_at: '2026-12-03T12:00:00Z',
		moved: false,
		...over
	};
}

describe('factsLine', () => {
	it('says of a waiting pair what there is to judge it by', () => {
		expect(factsLine(pair(), 'pottery', NOW)).toBe(
			'pottery · 2 and 5 lessons · names share a word · 82% sure they are the same · 3d ago'
		);
	});

	it.each([
		[0.29, '29% sure'],
		[0.999, '99% sure'],
		[1, '99% sure'],
		[0.004, '1% sure']
	])('gives a share of %d as %s', (probability, words) => {
		expect(factsLine(pair({ probability }), 'pottery', NOW)).toContain(`· ${words} they`);
	});

	it('leaves out a share that was not given, and keeps a code it does not know', () => {
		const found_by = 'same_file' as TopicMerge['found_by'];
		expect(factsLine(pair({ probability: null, found_by }), 'pottery', NOW)).toBe(
			'pottery · 2 and 5 lessons · same_file · 3d ago'
		);
	});

	it.each([
		[
			{ status: 'merged', lessons: 1 },
			'pottery · merged by mike · 1 lesson moved · 82% sure they are the same · 12 Dec, 14:02'
		],
		[
			{ status: 'kept_apart', decided_by: 'operator' },
			'pottery · kept apart by hand · 12 Dec, 14:02'
		],
		[{ status: 'undone', decided_by: 'operator' }, 'pottery · merge undone by hand · 12 Dec, 14:02']
	] as const)('says who decided a pair and when: %o', (over, line) => {
		expect(factsLine(pair(over), 'pottery', NOW)).toBe(line);
	});
});

describe('answersOf', () => {
	it('offers both answers while a pair waits', () => {
		expect(answersOf(pair())).toEqual([
			{
				together: true,
				label: 'Same topic',
				does: 'The 2 lessons of kiln-firing move to kiln-firings.'
			},
			{
				together: false,
				label: 'Different topics',
				does: 'No lesson moves, and mike does not suggest this pair again.'
			}
		]);
	});

	it.each([
		[0, 'kiln-firing has no lesson left to move.'],
		[1, 'The one lesson of kiln-firing moves to kiln-firings.']
	])('counts %d lessons in words', (from_lessons, does) => {
		expect(answersOf(pair({ from_lessons }))[0]?.does).toBe(does);
	});

	it('offers only the way back once a pair is decided', () => {
		const labels = (status: TopicMerge['status']) =>
			answersOf(pair({ status })).map((a) => a.label);
		expect(labels('merged')).toEqual(['Undo the merge']);
		expect(labels('kept_apart')).toEqual(['Same topic']);
		expect(labels('undone')).toEqual(['Same topic']);
	});

	it('knows which status each answer gives', () => {
		expect(statusAfter(pair(), true)).toBe('merged');
		expect(statusAfter(pair(), false)).toBe('kept_apart');
		expect(statusAfter(pair({ status: 'merged' }), false)).toBe('undone');
		expect(statusAfter(pair({ status: 'undone' }), true)).toBe('merged');
	});
});

describe('what was decided', () => {
	it('is said with who and when for a pair decided earlier', () => {
		expect(decidedSentence(pair())).toBeNull();
		expect(decidedSentence(pair({ status: 'merged', lessons: 2 }))).toBe(
			'Merged by mike on 12 Dec, 14:02. 2 lessons moved to kiln-firings.'
		);
		expect(decidedSentence(pair({ status: 'kept_apart', decided_by: 'operator' }))).toBe(
			'Kept apart by hand on 12 Dec, 14:02. No lesson moved.'
		);
		expect(decidedSentence(pair({ status: 'undone', decided_by: 'operator', lessons: 2 }))).toBe(
			'Merge undone by hand on 12 Dec, 14:02. 2 lessons went back to kiln-firing.'
		);
	});

	it('is said without the time straight after the answer', () => {
		const merged = pair({ status: 'merged', lessons: 2, decided_by: 'operator' });
		expect(resultSentence(pair(), merged)).toBe('Merged by hand. 2 lessons moved to kiln-firings.');
		expect(resultSentence(pair(), pair({ status: 'kept_apart' }))).toBe(
			'Kept apart. No lesson moved.'
		);
		expect(resultSentence(merged, pair({ status: 'undone', lessons: 2 }))).toBe(
			'Merge undone. 2 lessons went back to kiln-firing.'
		);
	});

	it('says when fewer lessons went back than had moved', () => {
		const merged = pair({ status: 'merged', lessons: 2 });
		expect(resultSentence(merged, pair({ status: 'undone', lessons: 1 }))).toBe(
			'Merge undone. 1 of 2 lessons went back to kiln-firing; the rest have been filed elsewhere since.'
		);
		expect(resultSentence(merged, pair({ status: 'undone', lessons: 0 }))).toBe(
			'Merge undone. No lesson went back to kiln-firing: all have been filed elsewhere since.'
		);
	});

	it('changes the word between the two names', () => {
		expect(betweenTopics(pair())).toBe('and');
		expect(betweenTopics(pair({ status: 'merged' }))).toBe('merged into');
	});
});

describe('the views', () => {
	it('opens the waiting pairs for an address that names no known view', () => {
		expect([null, '', 'waiting', 'merged', 'apart'].map(topicMergeViewOf)).toEqual([
			'waiting',
			'waiting',
			'waiting',
			'merged',
			'apart'
		]);
	});

	it('lists the newest first, waiting pairs by when they were found', () => {
		const rows = [
			pair({ id: 1, created_at: '2026-12-01T00:00:00Z', decided_at: '2026-12-20T00:00:00Z' }),
			pair({ id: 2, created_at: '2026-12-02T00:00:00Z', decided_at: '2026-12-02T00:00:00Z' }),
			pair({ id: 3, status: 'undone', decided_at: '2026-12-05T00:00:00Z' }),
			pair({ id: 4, status: 'kept_apart', decided_at: '2026-12-05T00:00:00Z' })
		];
		expect(rowsOfView(rows, 'waiting').map((row) => row.id)).toEqual([2, 1]);
		expect(rowsOfView(rows, 'apart').map((row) => row.id)).toEqual([4, 3]);
		expect(rowsOfView(rows, 'merged')).toEqual([]);
	});

	it('keeps one row for a pair, the one decided last', () => {
		const old = pair({ decided_at: '2026-12-01T00:00:00Z' });
		const merged = pair({ status: 'merged', decided_at: '2026-12-01T00:00:00.5Z' });
		expect(latestRows([old], [merged])).toEqual([merged]);
		expect(latestRows([merged], [old])).toEqual([merged]);
	});

	it('says when a list was cut off', () => {
		const many = (status: TopicMerge['status'], n: number) =>
			Array.from({ length: n }, (_, id) => pair({ id, status }));
		expect(cutOffLine(many('suggested', 199), 'waiting')).toBeNull();
		expect(cutOffLine(many('suggested', 200), 'waiting')).toBe('Only the newest 200 are listed.');
		expect(cutOffLine(many('undone', 200), 'apart')).toContain('newest 200 undone');
	});
});

describe('the lessons of a pair', () => {
	it('stand with the topic they came from', () => {
		const merged = pair({ status: 'merged', lessons: 1 });
		const sides = lessonsBySide(merged, [
			lesson({ id: 1, topic: 'kiln-firings', moved: true }),
			lesson({ id: 2, topic: 'kiln-firings' }),
			lesson({ id: 3, topic: 'kiln-firing' })
		]);
		expect(sides.from.map((l) => l.id)).toEqual([1, 3]);
		expect(sides.to.map((l) => l.id)).toEqual([2]);
	});

	it('stand under a heading that says where a merge left them', () => {
		const merged = pair({ status: 'merged', lessons: 2 });
		expect(sideName(merged, 'from')).toBe('Moved from kiln-firing');
		expect(sideName(merged, 'to')).toBe('Already in kiln-firings');
		for (const status of ['suggested', 'kept_apart', 'undone'] as const) {
			expect(sideName(pair({ status }), 'from')).toBe('kiln-firing');
			expect(sideName(pair({ status }), 'to')).toBe('kiln-firings');
		}
	});

	it('stand above each other when one is long and the other is not, the short one first', () => {
		const beside = { order: ['from', 'to'], stacked: false };
		for (const [from, to] of [
			[0, 0],
			[1, 5],
			[3, 6],
			[17, 6],
			[40, 40]
		] as const) {
			expect(sidesDrawn(from, to), `${from} and ${to}`).toEqual(beside);
		}
		expect(sidesDrawn(1, 17)).toEqual({ order: ['from', 'to'], stacked: true });
		expect(sidesDrawn(17, 1)).toEqual({ order: ['to', 'from'], stacked: true });
		expect(sidesDrawn(0, 6)).toEqual({ order: ['from', 'to'], stacked: true });
	});

	it('are missed in words that fit why', () => {
		const merged = pair({ status: 'merged', lessons: 1 });
		expect(emptySide(merged, 'from')).toBe('The lessons that moved are no longer active.');
		expect(emptySide(merged, 'to')).toBe('No lesson had this topic before the merge.');
		expect(emptySide(pair(), 'to')).toBe('No active lesson has this topic now.');
		expect(emptySide(pair(), 'from')).toBe('No active lesson has this topic now.');
	});
});
