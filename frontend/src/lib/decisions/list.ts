import type { PointState, PointSummary, Share } from '$lib/api/decisions';
import { areaOf, groupByArea } from './areas';

export type SortKey = 'asked' | 'answered' | 'applied' | 'time' | 'proven' | 'clues' | 'effect';
export type SortDir = 'asc' | 'desc';
export interface Sort {
	key: SortKey;
	dir: SortDir;
}

/** What the reader chose: a state, words to look for, and a column to sort on. */
export interface ListChoice {
	state: PointState | null;
	query: string;
	sort: Sort | null;
}

const shareOf = (share: Share | undefined) =>
	share !== undefined && share.total > 0 ? share.right / share.total : null;

const whenAsked = (point: PointSummary, value: number | null | undefined) =>
	point.volume !== undefined && point.volume.asked > 0 ? (value ?? null) : null;

/** What each column sorts on. Null where the cell shows no value. */
const VALUES: Record<SortKey, (point: PointSummary) => number | null> = {
	asked: (p) => p.volume?.asked ?? null,
	answered: (p) => whenAsked(p, p.volume?.answered),
	applied: (p) => whenAsked(p, p.volume?.applied),
	time: (p) => whenAsked(p, p.time?.p50_ms),
	proven: (p) => shareOf(p.labels?.independent),
	clues: (p) => p.labels?.partial?.total || null,
	effect: (p) => (p.effects?.recorded ? p.effects.delivered : null)
};

export function isSortKey(key: string | null): key is SortKey {
	return key !== null && Object.hasOwn(VALUES, key);
}

/** A first click sorts from the largest, a second from the smallest, a third goes back to the areas. */
export function nextSort(sort: Sort | null, key: SortKey): Sort | null {
	if (sort?.key !== key) return { key, dir: 'desc' };
	return sort.dir === 'desc' ? { key, dir: 'asc' } : null;
}

export function matchesQuery(point: PointSummary, query: string): boolean {
	const wanted = query.trim().toLowerCase();
	if (wanted === '') return true;
	return [
		point.label,
		point.point,
		areaOf(point.area).label,
		...(point.variants ?? []),
		point.answered_by?.name ?? ''
	].some((text) => text?.toLowerCase().includes(wanted));
}

/** Area by area, and inside an area as the server sends them. */
export function areaOrder(points: readonly PointSummary[]): PointSummary[] {
	return groupByArea(points).flatMap((group) => group.rows);
}

/**
 * The ids to show, in order. Rows without a value stand last whichever way the column runs, and
 * equal ones keep the order of the areas.
 */
export function arrange(points: readonly PointSummary[], choice: ListChoice): string[] {
	const shown = areaOrder(points).filter(
		(p) => (choice.state === null || p.state === choice.state) && matchesQuery(p, choice.query)
	);
	const { sort } = choice;
	if (sort === null) return shown.map((p) => p.point);
	const value = VALUES[sort.key];
	const sign = sort.dir === 'desc' ? -1 : 1;
	return shown
		.map((p) => ({ id: p.point, value: value(p) }))
		.sort((a, b) => {
			if (a.value === null || b.value === null)
				return Number(a.value === null) - Number(b.value === null);
			return sign * (a.value - b.value);
		})
		.map((row) => row.id);
}

/** "v5" for `lesson_supply_v5`. A name that does not start with its point is left whole. */
export function versionName(point: string, questionSet: string): string {
	return questionSet.startsWith(`${point}_`) ? questionSet.slice(point.length + 1) : questionSet;
}

/** The model that answers at least half of the points that have an answerer. */
export function commonAnswerer(points: readonly PointSummary[]): string | null {
	const answered = points.filter((p) => p.answered_by);
	const counts = new Map<string, number>();
	for (const { answered_by: by } of answered)
		if (by?.kind === 'model') counts.set(by.name, (counts.get(by.name) ?? 0) + 1);
	const [name, count] = [...counts].sort((a, b) => b[1] - a[1])[0] ?? [null, 0];
	return name !== null && count * 2 >= answered.length ? name : null;
}

/** The grey words after a name: versions, a mode other than on, and whoever answers when it is not the usual model. */
export function marksOf(point: PointSummary, usual: string | null): string[] {
	const marks = (point.variants ?? []).map((set) => versionName(point.point, set));
	if (point.policy?.mode === 'shadow') marks.push('record only');
	if (point.policy?.mode === 'off') marks.push('off');
	if (point.policy?.exceptions?.length) marks.push('differs by fleet');
	const by = point.answered_by;
	if (by?.kind === 'rule') marks.push('rule in code');
	if (by?.kind === 'learned') marks.push('learned model');
	if (by?.kind === 'model' && by.name !== usual) marks.push(by.name);
	if (by?.kind === 'model' && point.learning?.active > 0)
		marks.push(`${point.learning.active} learned`);
	return marks;
}

const NOT_SENT = '—';

/** The figures of the band. A field no point sends is a dash, never a zero. */
export function listFacts(
	points: readonly PointSummary[]
): { label: string; value: string | number }[] {
	const sum = (value: (p: PointSummary) => number | undefined) => {
		const sent = points.map(value).filter((n) => n !== undefined);
		return sent.length === 0 ? NOT_SENT : sent.reduce((a, b) => a + b, 0);
	};
	const of = (value: (p: PointSummary) => number | undefined) =>
		points.every((p) => value(p) === undefined)
			? NOT_SENT
			: `${points.filter((p) => (value(p) ?? 0) > 0).length} of ${points.length}`;
	return [
		{ label: 'Points asked', value: of((p) => p.volume?.asked) },
		{ label: 'Times asked', value: sum((p) => p.volume?.asked) },
		{ label: 'Applied', value: sum((p) => p.volume?.applied) },
		{
			label: 'Not answered',
			value: sum((p) =>
				p.volume?.asked === undefined || p.volume.answered === undefined
					? undefined
					: p.volume.asked - p.volume.answered
			)
		},
		{ label: 'Points with proven cases', value: of((p) => p.labels?.independent?.total) }
	];
}

export function hasProvenCase(points: readonly PointSummary[]): boolean {
	return points.some((p) => (p.labels?.independent?.total ?? 0) > 0);
}
