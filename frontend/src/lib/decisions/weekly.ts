import type {
	AnswererWeek,
	DecisionPointRow,
	LabelWriter,
	LessonHoldsWeek,
	LocalAnswerWeek
} from '$lib/api/decisions';
import { formatCount, formatMs } from './format';
import { methodWord } from './words';

export interface Answerer {
	id: string;
	name: string;
}

export interface RateFigures {
	right: number;
	total: number;
	asked: boolean;
	title: string;
}

/** The cells of one answerer, or of all of them when `answerer` is null. */
export interface WeekCells<T> {
	answerer: Answerer | null;
	cells: T[];
}

interface LineBase {
	key: string;
	label: string;
	tip?: string;
}

export type DetailLine =
	| (LineBase & { kind: 'text'; rows: WeekCells<string>[] })
	| (LineBase & { kind: 'rate'; rows: WeekCells<RateFigures>[] });

export const JEV = 'jev';

export function nameOf(answerer: string): string {
	if (answerer === JEV) return 'Jev';
	if (answerer.split('/').includes('learned')) return methodWord('learned');
	const name = answerer.split('/').at(-1) ?? answerer;
	return isClaude(answerer) ? `Claude ${name}` : name;
}

function isClaude(answerer: string): boolean {
	return answerer.startsWith('claude/');
}

/** Whoever answers all the turn judge's questions. The others are asked the one question only. */
export function isJudge(answerer: string): boolean {
	return answerer === JEV || isClaude(answerer) || answerer.startsWith('local/');
}

const WRITER_LINES: readonly { writer: LabelWriter; label: string; tip?: string }[] = [
	{ writer: 'operator', label: 'Labels by the operator' },
	{ writer: 'git', label: 'Labels from git' },
	{ writer: 'session', label: 'Labels from later in the session' },
	{ writer: 'code', label: 'Labels by a rule in code' },
	{ writer: 'claude', label: 'Labels by Claude' },
	{ writer: 'jev', label: 'Labels by Jev' },
	{
		writer: 'our_model',
		label: "Own model's labels",
		tip: "mike's own model judged the outcome itself. Not counted in any share of matched answers."
	},
	{
		writer: 'mixed',
		label: 'Labels by several writers',
		tip: 'From before 25 December 2026. Counted in no share.'
	},
	{
		writer: 'unknown',
		label: 'Labels with no known writer',
		tip: 'Counted in no share.'
	}
];

// A week is a plain date: read and written in UTC, no time zone can move it to the Sunday before.
function dayOf(week: string, plusDays = 0): Date {
	const day = new Date(`${week}T00:00:00Z`);
	day.setUTCDate(day.getUTCDate() + plusDays);
	return day;
}

const SHORT = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'short', timeZone: 'UTC' });
const LONG = new Intl.DateTimeFormat('en-GB', { day: 'numeric', month: 'long', timeZone: 'UTC' });

export function weekHeading(week: string): string {
	return SHORT.format(dayOf(week));
}

function inWeek(week: string, words: string): string {
	return `Week of ${LONG.format(dayOf(week))}: ${words}`;
}

/** Jev first, then the others by name. */
export function answerersOf(weekly: readonly { answerer: string }[]): Answerer[] {
	const ids = [...new Set(weekly.map((w) => w.answerer))];
	return ids
		.map((id) => ({ id, name: nameOf(id) }))
		.sort((a, b) => {
			if (a.id === JEV || b.id === JEV) return a.id === JEV ? -1 : 1;
			return a.name.localeCompare(b.name) || a.id.localeCompare(b.id);
		});
}

type Entry = AnswererWeek | undefined;

function entryOf(weekly: readonly AnswererWeek[], answerer: string, week: string): Entry {
	return weekly.find((w) => w.answerer === answerer && w.week === week);
}

function rate(week: string, right: number, total: number, calls: number): RateFigures {
	const asked = calls > 0;
	const callWords = `${formatCount(calls)} ${calls === 1 ? 'call' : 'calls'}`;
	const words =
		total > 0
			? `${formatCount(right)} of ${formatCount(total)} matched`
			: asked
				? `${callWords}, no labels`
				: 'no calls';
	return { right, total, asked, title: inWeek(week, words) };
}

/** Not every call was unsure, so a week without a label shows no empty track. */
function unsureRate(week: string, right: number, total: number): RateFigures {
	if (total > 0) return rate(week, right, total, 0);
	return { right: 0, total: 0, asked: false, title: inWeek(week, 'no labels') };
}

/** Whose labels the table of all points shows. A server that does not split them has one mixed share. */
export type WeekLabels = 'claude' | 'events' | 'mixed';

export function hasSplitLabels(rows: readonly DecisionPointRow[]): boolean {
	return rows.some((row) =>
		row.weekly?.some((w) => w.claude !== undefined && w.events !== undefined)
	);
}

export type WeekCell =
	| ({ kind: 'share' } & RateFigures)
	| { kind: 'clues'; for: number; against: number; asked: boolean; title: string };

function shareCell(week: string, e: Entry, labels: 'claude' | 'mixed'): WeekCell {
	const calls = e?.calls ?? 0;
	if (labels === 'mixed')
		return { kind: 'share', ...rate(week, e?.checked_right ?? 0, e?.checked ?? 0, calls) };
	const { right = 0, total = 0 } = e?.claude ?? {};
	const cell = rate(week, right, total, calls);
	if (total === 0) return { kind: 'share', ...cell };
	const words = `the same answer as Claude ${formatCount(right)} of ${formatCount(total)} times`;
	return { kind: 'share', ...cell, title: inWeek(week, words) };
}

/** Clues are counted for and against, never divided. */
function cluesCell(week: string, e: Entry): WeekCell {
	const { right = 0, total = 0 } = e?.events ?? {};
	const against = total - right;
	const asked = (e?.calls ?? 0) > 0;
	const words =
		total > 0
			? `${formatCount(right)} for, ${formatCount(against)} against`
			: asked
				? 'no clues'
				: 'no calls';
	return { kind: 'clues', for: right, against, asked, title: inWeek(week, words) };
}

/** A point in the table of all points: one line of cells per answerer. */
export function pointWeeks(
	weekly: readonly AnswererWeek[],
	weeks: readonly string[],
	labels: WeekLabels
): { answerer: Answerer; cells: WeekCell[] }[] {
	return answerersOf(weekly).map((answerer) => ({
		answerer,
		cells: weeks.map((week) => {
			const e = entryOf(weekly, answerer.id, week);
			return labels === 'events' ? cluesCell(week, e) : shareCell(week, e, labels);
		})
	}));
}

interface CellRule<T> {
	cell: (entry: Entry, week: string) => T;
	/** What two answerers are compared on. Empty when the cell shows nothing. */
	shows: (cell: T) => string;
}

/**
 * One line of cells per answerer that has something to show, or a single one when the answerers
 * agree in every week that more than one of them answered.
 */
function split<T>(
	weekly: readonly AnswererWeek[],
	weeks: readonly string[],
	rule: CellRule<T>
): WeekCells<T>[] {
	const answerers = answerersOf(weekly);
	const lines = answerers.map((answerer) => {
		const entries = weeks.map((week) => entryOf(weekly, answerer.id, week));
		return { answerer, entries, cells: weeks.map((week, i) => rule.cell(entries[i], week)) };
	});
	const first = lines[0];
	if (first === undefined) return [];
	if (lines.length === 1) return [{ answerer: null, cells: first.cells }];

	const perWeek = weeks.map((_, i) => lines.filter((line) => line.entries[i] !== undefined));
	const shared = perWeek
		.map((who, i) => who.map((line) => rule.shows(line.cells[i] as T)))
		.filter((values) => values.length > 1);
	if (shared.length > 0 && shared.every((values) => new Set(values).size === 1)) {
		const cells = weeks.map((_, i) => (perWeek[i]?.[0] ?? first).cells[i] as T);
		return [{ answerer: null, cells }];
	}
	return lines
		.filter((line) => line.cells.some((cell) => rule.shows(cell) !== ''))
		.map(({ answerer, cells }) => ({ answerer, cells }));
}

function countOrBlank(value: number | undefined): string {
	return value ? formatCount(value) : '';
}

const showsText = (text: string): string => text;
const showsRate = (cell: RateFigures): string =>
	cell.total > 0 ? `${cell.right}/${cell.total}` : cell.asked ? 'asked' : '';

function holdLines(holds: readonly LessonHoldsWeek[], weeks: readonly string[]): DetailLine[] {
	const at = (week: string) => holds.find((h) => h.week === week);
	return [
		{
			key: 'held-sent',
			kind: 'text',
			label: 'Held lessons sent anyway',
			tip: 'Lessons held back that were sent anyway, to see whether holding them was right.',
			rows: [{ answerer: null, cells: weeks.map((week) => countOrBlank(at(week)?.let_through)) }]
		},
		{
			key: 'held-right',
			kind: 'rate',
			label: 'Label agreed with holding',
			rows: [
				{
					answerer: null,
					cells: weeks.map((week) => {
						const { let_through: sent = 0, judged = 0, right = 0 } = at(week) ?? {};
						const words =
							judged > 0
								? `${formatCount(right)} of ${formatCount(judged)} matched`
								: sent > 0
									? `${formatCount(sent)} sent, none judged`
									: 'none sent';
						return { right, total: judged, asked: sent > 0, title: inWeek(week, words) };
					})
				}
			]
		}
	];
}

/** A week of turns both answered. Its count is of shared turns, not of Jev's calls that week. */
function sharedRate(week: string, right: number, total: number, turns: number): RateFigures {
	const words =
		total > 0
			? `${formatCount(right)} of ${formatCount(total)} matched`
			: turns > 0
				? `${formatCount(turns)} ${turns === 1 ? 'turn' : 'turns'} answered by both, no labels`
				: 'no turns answered by both';
	return { right, total, asked: turns > 0, title: inWeek(week, words) };
}

/** The judge of the turn beside the local model on one question, over the turns both answered. */
function localLines(answers: readonly LocalAnswerWeek[], weeks: readonly string[]): DetailLine[] {
	const local = answers.filter((a) => weeks.includes(a.week));
	const named = answerersOf(local);
	const models = named.filter((a) => !isJudge(a.id));
	const only = models.length === 1 ? models[0] : undefined;
	const everyone = named.map((a) => (a === only ? { ...a, name: 'Local model' } : a));
	const cellsOf = <T>(id: string, cell: (entry: LocalAnswerWeek | undefined, week: string) => T) =>
		weeks.map((week) =>
			cell(
				local.find((a) => a.answerer === id && a.week === week),
				week
			)
		);
	const rates = (cell: (entry: LocalAnswerWeek | undefined, week: string) => RateFigures) =>
		everyone.map((answerer) => ({ answerer, cells: cellsOf(answerer.id, cell) }));
	const texts = (cell: (entry: LocalAnswerWeek | undefined) => string) =>
		models.map((model) => ({
			answerer: model === only ? null : model,
			cells: cellsOf(model.id, cell)
		}));

	const lines: DetailLine[] = [];
	if (local.some((a) => a.checked > 0))
		lines.push({
			key: 'local-checked',
			kind: 'rate',
			label: 'Same answer on corrections',
			tip: "Was the turn corrected? Only this question, over the turns the local model also answered. Checked against Claude's second answer.",
			rows: rates((a, week) =>
				sharedRate(week, a?.checked_right ?? 0, a?.checked ?? 0, a?.answered ?? 0)
			)
		});
	if (local.some((a) => a.unsure > 0))
		lines.push({
			key: 'local-unsure',
			kind: 'rate',
			label: 'Same answer on corrections, judge unsure',
			tip: "The same question, over the turns the turn judge was unsure about, checked against Claude's answer. The line 'Same answer when the judge was unsure' above counts its whole verdict on a turn.",
			rows: rates((a, week) => unsureRate(week, a?.unsure_right ?? 0, a?.unsure ?? 0)).filter(
				({ cells }) => cells.some((cell) => cell.total > 0)
			)
		});
	if (models.length > 0)
		lines.push(
			{
				key: 'local-answered',
				kind: 'text',
				label: 'Answers by the local model',
				rows: texts((a) => countOrBlank(a?.answered))
			},
			{
				key: 'local-median',
				kind: 'text',
				label: 'Median time of the local model',
				rows: texts((a) => (a?.latency_p50_ms == null ? '' : formatMs(a.latency_p50_ms)))
			}
		);
	if (local.some((a) => !isJudge(a.answerer) && (a.decided ?? 0) > 0))
		lines.push({
			key: 'local-decided',
			kind: 'text',
			label: 'Turns decided by the local model',
			tip: "Turns whose verdict took the local model's answer to whether the turn was corrected. The judge's own answer decides when the local model gives none in time.",
			rows: texts((a) => countOrBlank(a?.decided))
		});
	return lines;
}

/** The weekly lines of an opened row, each only when it has something to show. */
export function detailLines(
	row: DecisionPointRow,
	weeks: readonly string[],
	holds: readonly LessonHoldsWeek[]
): DetailLine[] {
	const weekly = (row.weekly ?? []).filter((w) => weeks.includes(w.week));
	const text = (cell: (entry: Entry) => string) =>
		split<string>(weekly, weeks, { cell, shows: showsText });
	const rates = (cell: (entry: Entry, week: string) => RateFigures) =>
		split<RateFigures>(weekly, weeks, { cell, shows: showsRate });

	const lines: DetailLine[] = [];
	if (weekly.length > 0)
		lines.push({
			key: 'calls',
			kind: 'text',
			label: 'Calls',
			rows: text((e) => countOrBlank(e?.calls))
		});
	if (weekly.some((w) => w.latency_p50_ms !== null))
		lines.push({
			key: 'median',
			kind: 'text',
			label: 'Median time',
			rows: text((e) => (e?.latency_p50_ms == null ? '' : formatMs(e.latency_p50_ms)))
		});
	if (weekly.some((w) => (w.claude?.total ?? 0) > 0))
		lines.push({
			key: 'claude',
			kind: 'rate',
			label: 'Same answer as Claude',
			rows: rates((e, week) =>
				rate(week, e?.claude?.right ?? 0, e?.claude?.total ?? 0, e?.calls ?? 0)
			)
		});
	if (weekly.some((w) => w.unsure > 0))
		lines.push({
			key: 'unsure',
			kind: 'rate',
			label: 'Same answer when the judge was unsure',
			rows: rates((e, week) => unsureRate(week, e?.unsure_right ?? 0, e?.unsure ?? 0))
		});
	for (const { writer, label, tip } of WRITER_LINES) {
		if (!weekly.some((w) => (w.writers[writer] ?? 0) > 0)) continue;
		lines.push({
			key: `writer-${writer}`,
			kind: 'text',
			label,
			tip,
			rows: text((e) => countOrBlank(e?.writers[writer]))
		});
	}
	lines.push(...localLines(row.local_answers ?? [], weeks));
	if (row.point === 'lesson_supply' && holds.length > 0) lines.push(...holdLines(holds, weeks));
	return lines;
}
