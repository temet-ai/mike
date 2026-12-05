import type {
	CacheBreak,
	CacheBreakDetail,
	CacheBreakGroup,
	CacheBreakLocation
} from '$lib/api/cacheBreaks';
import { formatTimeSpent } from '$lib/time';
import { stageLabel } from '$lib/settings/stageLabel';
import { toolDisplayName } from '$lib/components/tool-calls/toolSummary';

export const COLUMN_TOOLTIPS = {
	kind: 'A break rewrote cache the request should have read. An expiry resumed after the cache had lapsed.',
	cause:
		'mike names the pipeline stage that changed the prompt. Claude Code means the client changed its own tools, system or history. Unknown means nothing explains it.',
	where: 'The part of the prompt where the cached prefix stopped matching.',
	tokens: 'Tokens written to cache that the request should have read.',
	gap: 'Time since the previous request in the session.'
} as const;

const LOCATION_LABELS: Record<CacheBreakLocation, string> = {
	tools: 'tools',
	system: 'system',
	messages_prefix: 'earlier messages',
	delta: 'new turn',
	continuation: 'continuation',
	chain: 'chain',
	none: 'none',
	unreadable: 'unreadable'
};

export function locationLabel(location: string | null): string {
	if (location === null) return '—';
	return Object.hasOwn(LOCATION_LABELS, location)
		? LOCATION_LABELS[location as CacheBreakLocation]
		: location;
}

export function formatTokens(tokens: number): string {
	return tokens.toLocaleString('en-US');
}

export function formatGap(seconds: number): string {
	return formatTimeSpent(seconds);
}

export function plural(count: number, noun: string): string {
	return `${count.toLocaleString('en-US')} ${noun}${count === 1 ? '' : 's'}`;
}

type Causal = Pick<CacheBreak, 'cause' | 'stage' | 'location' | 'woken_by'>;

/** The cause as one phrase, with mike's stage name first when mike made the change. */
export function causeLabel(item: Causal): string {
	switch (item.cause) {
		case 'mike':
			return item.stage ? stageLabel(item.stage) : 'mike';
		case 'client':
			return 'Claude Code';
		case 'expired':
			return item.woken_by ? `expired, woken by ${item.woken_by}` : 'expired';
		default:
			return 'unknown';
	}
}

/** The group heading: the cause plus where the prefix broke, for causes that have one. */
export function groupLabel(group: CacheBreakGroup): string {
	const base = causeLabel(group);
	if (group.cause === 'mike' || group.cause === 'expired' || group.location === null) return base;
	return `${base} · ${locationLabel(group.location)}`;
}

const CAUSE_ORDER = { mike: 0, client: 1, unknown: 2, expired: 3 } as const;

/** Mike-caused first, then client, unknown and expiries; the server's order holds within each. */
export function orderGroups(groups: readonly CacheBreakGroup[]): CacheBreakGroup[] {
	return groups
		.map((group, index) => ({ group, index }))
		.sort((a, b) => CAUSE_ORDER[a.group.cause] - CAUSE_ORDER[b.group.cause] || a.index - b.index)
		.map(({ group }) => group);
}

export function groupKey(group: CacheBreakGroup): string {
	return [group.kind, group.cause, group.stage, group.location, group.woken_by].join('|');
}

export function totals(groups: readonly CacheBreakGroup[]): { breaks: number; tokens: number } {
	let breaks = 0;
	let tokens = 0;
	for (const group of groups) {
		breaks += group.breaks;
		tokens += group.tokens_rewritten;
	}
	return { breaks, tokens };
}

function list(values: string[] | undefined): string[] {
	return Array.isArray(values) ? values : [];
}

/** Short facts the scanner found about one break, for the line under its cause. */
const FILTER_STATES: Record<string, string> = {
	filter_rule_matched: 'rules matched',
	filter_replay_applied: 'edits replayed'
};

function filterState(code: string): string {
	return FILTER_STATES[code] ?? code.replaceAll('_', ' ');
}

function filterChange(from: string | null | undefined, to: string | null | undefined): string {
	if (from && to) return `${filterState(from)} → ${filterState(to)}`;
	if (to) return filterState(to);
	if (from) return `${filterState(from)} removed`;
	return 'changed';
}

/** Where in the conversation the change starts. The first message is the usual case and says nothing. */
function messageNote(index: number): string | null {
	return index === 0 ? null : `from message ${index + 1}`;
}

/** The other stages that touched the request; the one named as the cause is already the cause line. */
function otherStages(detail: CacheBreakDetail, causeStage: string | null | undefined): string[] {
	const cause = causeStage ? stageLabel(causeStage) : null;
	return list(detail.applied_stages)
		.map(stageLabel)
		.filter((label) => label !== cause);
}

export function detailNotes(
	detail: CacheBreakDetail | null | undefined,
	causeStage?: string | null
): string[] {
	if (!detail) return [];
	const notes: string[] = [];
	const added = list(detail.tools_added).map(toolDisplayName);
	const removed = list(detail.tools_removed).map(toolDisplayName);
	if (added.length > 0) notes.push(`tools added: ${added.join(', ')}`);
	if (removed.length > 0) notes.push(`tools removed: ${removed.join(', ')}`);
	if (detail.filter_from !== undefined || detail.filter_to !== undefined) {
		notes.push(`filter ${filterChange(detail.filter_from, detail.filter_to)}`);
	}
	const stages = otherStages(detail, causeStage);
	if (stages.length > 0) notes.push(`also applied: ${stages.join(', ')}`);
	if (typeof detail.message === 'number') {
		const line = messageNote(detail.message);
		if (line) notes.push(line);
	}
	return notes;
}

/** One fact under a cause: a lead-in and the names it lists, each of which stays whole on a line. */
export interface DetailNotePart {
	lead: string;
	items: string[];
}

/** The same facts as `detailNotes`, with each tool, stage or value kept as its own item. */
export function detailNoteParts(
	detail: CacheBreakDetail | null | undefined,
	causeStage?: string | null
): DetailNotePart[] {
	if (!detail) return [];
	const parts: DetailNotePart[] = [];
	const added = list(detail.tools_added).map(toolDisplayName);
	const removed = list(detail.tools_removed).map(toolDisplayName);
	if (added.length > 0) parts.push({ lead: 'tools added:', items: added });
	if (removed.length > 0) parts.push({ lead: 'tools removed:', items: removed });
	if (detail.filter_from !== undefined || detail.filter_to !== undefined) {
		parts.push({
			lead: 'filter',
			items: [filterChange(detail.filter_from, detail.filter_to)]
		});
	}
	const stages = otherStages(detail, causeStage);
	if (stages.length > 0) parts.push({ lead: 'also applied:', items: stages });
	if (typeof detail.message === 'number') {
		const line = messageNote(detail.message);
		if (line) parts.push({ lead: line, items: [] });
	}
	return parts;
}
