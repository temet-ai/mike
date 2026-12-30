import { describe, expect, it } from 'vitest';
import type { PointSummary } from '$lib/api/decisions';
import { groupByArea } from './areas';
import { pointFixture, pointsFixture, without } from './__fixtures__/points';
import {
	areaOrder,
	arrange,
	commonAnswerer,
	hasProvenCase,
	listFacts,
	marksOf,
	nextSort,
	versionName,
	type ListChoice
} from './list';

const { points } = pointsFixture();
const ALL: ListChoice = { state: null, query: '', sort: null };
const ids = (choice: Partial<ListChoice>, of: PointSummary[] = points) =>
	arrange(of, { ...ALL, ...choice });

describe('order', () => {
	it('goes area by area, and inside an area as the server sends them', () => {
		const groups = groupByArea(points);
		expect(groups.map((g) => g.area.key)).toEqual([
			'steering',
			'judges',
			'memory and lessons',
			'capture',
			'fleet',
			'launch, mail and tools'
		]);
		expect(ids({})).toHaveLength(41);
		const [first, second, third, fourth] = ids({});
		expect([first, second, third, fourth]).toEqual([
			'prod_detect',
			'diagnostic_phrase',
			'weasel_after',
			'turn_judge'
		]);
	});

	it('puts points of an area it does not know last', () => {
		const [first, ...rest] = points as [PointSummary, ...PointSummary[]];
		expect(ids({}, [{ ...first, area: 'made up' }, ...rest]).at(-1)).toBe(first.point);
	});

	it.each(['asc', 'desc'] as const)('puts rows without a value last when it runs %s', (dir) => {
		const sorted = ids({ sort: { key: 'time', dir } });
		const blank = [
			'weasel_after',
			'lesson_shape',
			'skill_trigger',
			'fleet_wake_check',
			'gate_blame'
		];
		expect(sorted).toHaveLength(41);
		expect(sorted.slice(-5)).toEqual(blank);
	});

	it('keeps the order of the areas between equal rows, both ways', () => {
		const equal = points.map((p) => ({ ...p, volume: { ...p.volume, asked: 7 } }));
		const areas = areaOrder(points).map((p) => p.point);
		expect(ids({ sort: { key: 'asked', dir: 'desc' } }, equal)).toEqual(areas);
		expect(ids({ sort: { key: 'asked', dir: 'asc' } }, equal)).toEqual(areas);
	});

	it('sorts proof by its share and leaves points without a case out of the race', () => {
		const [first, second, third] = ids({ sort: { key: 'proven', dir: 'desc' } });
		expect([first, second, third]).toEqual(['turn_judge', 'thread_pick', 'project_merge']);
	});

	it('goes from largest to smallest to the areas', () => {
		const first = nextSort(null, 'time');
		const second = nextSort(first, 'time');
		expect([first, second, nextSort(second, 'time')]).toEqual([
			{ key: 'time', dir: 'desc' },
			{ key: 'time', dir: 'asc' },
			null
		]);
		expect(nextSort(second, 'asked')).toEqual({ key: 'asked', dir: 'desc' });
	});
});

describe('filter', () => {
	it('looks at names, ids, areas, versions and the answerer, whatever the case', () => {
		expect(ids({ query: 'TURN JUDGE' })).toEqual(['turn_judge']);
		expect(ids({ query: 'mail_reply' })).toEqual(['mail_reply_link']);
		expect(ids({ query: 'capture' })).toEqual(['probe_session', 'directive']);
		expect(ids({ query: 'verdict_program' })).toEqual(['supply_verdict']);
		expect(ids({ query: 'small-judge' })).toEqual(['topic_merge']);
	});

	it('works together with the state', () => {
		expect(ids({ state: 'inactive' })).toHaveLength(4);
		expect(ids({ state: 'inactive', query: 'fleet' })).toEqual(['fleet_wake_check']);
	});
});

describe('words of a row', () => {
	const usual = commonAnswerer(points);
	const marks = (point: string) => marksOf(pointFixture(point), usual);

	it('shortens a version only where it starts with the point', () => {
		expect(versionName('lesson_supply', 'lesson_supply_v5')).toBe('v5');
		expect(versionName('lesson_supply', 'shared_v1')).toBe('shared_v1');
	});

	it('names the mode and the answerer only where they differ', () => {
		expect(usual).toBe('qwen3-4b-decisions-2');
		expect(marks('change_author')).toEqual(['v6']);
		expect(marks('supply_verdict')).toEqual(['v5', 'program_v1']);
		expect(marks('topic_merge')).toEqual(['v3', 'record only', 'small-judge-1']);
		expect(marks('fleet_triage').at(-1)).toBe('differs by fleet');
		expect(marks('skill_trigger').at(-1)).toBe('off');
		expect(marks('lesson_shape').at(-1)).toBe('rule in code');
		expect(marks('session_judge').at(-1)).toBe('learned model');
	});

	it('names no usual model when none answers half of the points', () => {
		const mixed = points.map((p, i) => ({
			...p,
			answered_by: p.answered_by && { ...p.answered_by, name: `model-${i % 3}` }
		}));
		expect(commonAnswerer(mixed)).toBeNull();
	});
});

describe('the band', () => {
	it('counts points and calls, and never shares', () => {
		const facts = Object.fromEntries(listFacts(points).map((f) => [f.label, f.value]));
		expect(facts['Points asked']).toBe('36 of 41');
		expect(facts['Points with proven cases']).toBe('3 of 41');
		expect(hasProvenCase(points)).toBe(true);
		expect(hasProvenCase([pointFixture('change_author')])).toBe(false);
	});

	it.each(['volume', 'labels', 'time', 'effects', 'learning', 'policy', 'answered_by'] as const)(
		'survives a mike that does not send %s',
		(field) => {
			const older = points.map((p) => without(p, field));
			expect(ids({ sort: { key: 'asked', dir: 'desc' } }, older)).toHaveLength(41);
			expect(() => older.map((p) => marksOf(p, commonAnswerer(older)))).not.toThrow();
			const facts = listFacts(older).map((f) => f.value);
			expect(facts.includes('—')).toBe(field === 'volume' || field === 'labels');
		}
	);
});
