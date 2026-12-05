import { PITCH, type ChipRect, type NodeKind, type NodeState } from '$lib/board/types';
import type { BoardInput, GridLayout, StripLayout } from '$lib/board/router';
import type { IconKey } from '$lib/components/shared/board/icons';
import type { ColumnControl, ColumnState } from '$lib/components/shared/board/BoardColumn.svelte';
import { bornAtMs } from './born';
import {
	buildAgentIdentities,
	buildGroups,
	agentCountSummary,
	dispatchesLoaded,
	toolsLoaded,
	toolFamilyOf,
	type FlowAgentIdentity
} from './grouping';
import { rolesOf, type FlowRole } from './roles';
import { chipFor, type MikeChip } from './serviceRoles';
import { RECENT_EVENT_WINDOW_MS } from './traceModel';
import { buildCounts } from './counts';
import {
	agentStatusAt,
	openRequestIsLive,
	type AgentLiveStatus,
	type AgentStatusEvidence
} from './agentDetail';
import { formatLocalClock } from '$lib/time';
import { shortSessionId } from '$lib/format';
import { isMessageDelivery } from './messagePhases';
import { sessionRunStateAt } from './sessionRunState';
import type { FlowActivity, FlowDataset } from './types';

/**
 * Service nodes: wide enough for a name and a state such as "CAPTURE" over "RESPONSE" on two lines
 * when the on-screen text floor lifts the type to 13px on a tall board.
 */
const SVC_W = 150;
/** Tall enough for the name and status lines at that floor, with the text inside the border. */
const SVC_H = 44;
const S_X = 40;
const S_W = 300;
const A_X = S_X + S_W + 8;
/** Three agent columns of CW with a gutter, and the margins the connectors run in. */
const A_W = 888;
/** Where the mike column starts: after the agents column and the gutter the traces run in. */
const STRIP_X = A_X + A_W + 88;
/** Two service columns of SVC_W with a gap and a margin on each side for the spines. */
const STRIP_W = 348;
const OUT_X = STRIP_X + STRIP_W + 24;
/** The outside column's caption wraps its count under the label when the two do not fit. */
const OUT_W = 256;
/** The board's natural width: the outside column and a margin. */
export const BOARD_W = OUT_X + OUT_W + 16;
const AX0 = A_X + 28;
const AY0 = 100;
const COLS = 3;
const PITCH_X = 288;
const PITCH_Y = 70;
/** Wide enough for "frontend-developer" and "#10 · DONE 22:14:30" at the on-screen text floor. */
const CW = 272;
/** The session column's nodes: wide enough for "IDLE · 3 AGENTS RUNNING" inside the border. */
const S_NODE_X = 48;
const S_NODE_W = 288;
const CH = 58;
/** Tool chips hold a name and a state that may wrap to two lines. */
const TOOL_W = 240;
const TOOL_H = 52;
const TOOL_PITCH_X = 288;
const TOOL_ROW_Y = 60;
const TERM_HEAD_Y = 306;
const MIN_AGENT_ROWS = 3;
/** Space under a column's lowest content, and the height of its header and of a section label. */
const FOOT_PAD = 20;
const COLUMN_HEAD_H = 20;
const SECTION_LABEL_H = 18;
/** Space between a group label and the first node under it. */
const SECTION_GAP = 8;
const BACKGROUND_HEAD_Y = 364;

const REQUEST_VISUAL = ['r_capture', 'filters', 'composer', 'inject', 'compress'] as const;
const RESPONSE_VISUAL = ['s_capture', 'intercept', 'analyzers', 'extract', 'persist'] as const;
const BACKGROUND_VISUAL = ['judge', 'verifier', 'embed', 'mailbox', 'upkeep'] as const;

export const MIKE_OUT_PAIRS: ReadonlyArray<readonly [string, string]> = [
	['judge', 'openrouter'],
	['verifier', 'openrouter'],
	['embed', 'ollama']
];

const MAX_WINDOW_PAIRS = 40;

const TOOL_CHIP_KEYS: ReadonlySet<string> = new Set(['shell', 'files', 'browser', 'mike', 'xmcp']);

export interface LayoutChip {
	readonly key: string;
	readonly kind: NodeKind;
	readonly icon: IconKey;
	readonly x: number;
	readonly y: number;
	readonly w: number;
	readonly h: number;
	readonly name: string;
	readonly sub: string;
	readonly state: NodeState;
	readonly since: number | null;
}

export interface ColumnSpec {
	readonly key: string;
	readonly label: string;
	readonly x: number;
	readonly w: number;
	readonly count?: number;
	/** What the count leaves out, said beside it. */
	readonly note?: string;
	readonly summary?: string;
	readonly state?: ColumnState;
	readonly control?: ColumnControl;
	/** Where the column's frame ends: its lowest chip or section label plus the foot pad. */
	readonly bottom: number;
}

export interface SectionSpec {
	readonly key: string;
	readonly columnKey: string;
	readonly label: string;
	readonly y: number;
	/** Pixels the label starts past the column's padding, to clear connectors running down beside it. */
	readonly inset?: number;
	readonly count?: number;
	readonly summary?: string;
	readonly state?: ColumnState;
}

export interface BoardLayoutOpts {
	readonly stageW: number;
	readonly collapsed: boolean;
	readonly atMs: number;
	readonly selected: string | null;
	readonly calls: ReadonlyArray<readonly [string, string]>;
	readonly events: ReadonlyArray<readonly [string, string]>;
	readonly mikeOut: ReadonlyArray<readonly [string, string]>;
	/** How each agent's work ended, by identity key; the same evidence the agent pane reads. */
	readonly agentEvidence?: ReadonlyMap<string, AgentStatusEvidence>;
	/** What the session is called everywhere (sessionDisplayName); the session node reads "Session <id>" without it. */
	readonly sessionName?: string | null;
	/** The wall clock when the board shows the live edge; `atMs` when it replays the past. */
	readonly nowMs?: number;
}

export interface BoardLayoutResult {
	readonly input: BoardInput;
	readonly chips: readonly LayoutChip[];
	readonly columns: readonly ColumnSpec[];
	readonly sections: readonly SectionSpec[];
	readonly H: number;
	readonly keyOfActor: ReadonlyMap<string, string>;
	readonly actorOfKey: ReadonlyMap<string, string>;
}

export interface ActorKeyMaps {
	readonly keyOfActor: Map<string, string>;
	readonly actorOfKey: Map<string, string>;
	readonly agentIdentities: readonly FlowAgentIdentity[];
	readonly coordinatorId: string | null;
	readonly peerId: string | null;
	readonly roles: ReadonlyMap<string, FlowRole>;
}

function toolFamilyKey(role: FlowRole, label: string): string {
	if (role === 'mike-mcp') return 'mike';
	if (role.startsWith('other-mcp:')) return 'xmcp';
	const family = toolFamilyOf(label);
	return family === 'other' ? 'files' : family;
}

export function buildActorKeyMaps(dataset: FlowDataset): ActorKeyMaps {
	const roles = rolesOf(dataset.actors.values(), dataset.sessionId);
	const keyOfActor = new Map<string, string>();
	const actorOfKey = new Map<string, string>();
	const set = (actorId: string, key: string): void => {
		keyOfActor.set(actorId, key);
		if (!actorOfKey.has(key)) actorOfKey.set(key, actorId);
	};

	let coordinatorId: string | null = null;
	let peerId: string | null = null;
	for (const actor of dataset.actors.values()) {
		const role = roles.get(actor.id);
		if (role === 'coordinator') {
			coordinatorId = actor.id;
			set(actor.id, 'coord');
		} else if (role === 'peer' && peerId === null) {
			peerId = actor.id;
			set(actor.id, 'peer');
		} else if (role === 'sidecars') {
			set(actor.id, 'side');
		} else if (role === 'upstream') {
			set(actor.id, 'model');
		} else if (actor.id.startsWith('mailbox:')) {
			set(actor.id, 'mailbox');
		} else if (
			role === 'local-tools' ||
			role === 'mike-mcp' ||
			(role && role.startsWith('other-mcp:'))
		) {
			set(actor.id, toolFamilyKey(role, actor.label));
		}
	}

	const agentIdentities = buildAgentIdentities(dataset);
	agentIdentities.forEach((identity, i) => {
		const key = `w${i}`;
		const preferred =
			identity.workerActorIds[0] ?? identity.dispatchActorId ?? identity.actorIds[0];
		if (preferred !== undefined) set(preferred, key);
		for (const actorId of identity.actorIds) set(actorId, key);
	});

	return { keyOfActor, actorOfKey, agentIdentities, coordinatorId, peerId, roles };
}

export interface DerivedConnections {
	readonly calls: ReadonlyArray<readonly [string, string]>;
	readonly events: ReadonlyArray<readonly [string, string]>;
	readonly momentFallback: boolean;
}

function addPair(set: Map<string, [string, string]>, a: string, b: string): void {
	set.set(`${a}\u0000${b}`, [a, b]);
}

function targetActorIdFor(
	dataset: FlowDataset,
	activity: FlowActivity,
	coordinatorId: string | null
): string | null {
	for (const relationship of dataset.relationships.values()) {
		if (relationship.kind !== 'activity_request' || relationship.from_id !== activity.id) continue;
		if (relationship.to_id === null) continue;
		const targetActivity = dataset.activities.get(relationship.to_id);
		if (targetActivity) return targetActivity.actor_id;
	}
	return coordinatorId;
}

function callPairsInWindow(
	dataset: FlowDataset,
	maps: ActorKeyMaps,
	atMs: number | null
): Map<string, [string, string]> {
	const pairs = new Map<string, [string, string]>();
	for (const relationship of dataset.relationships.values()) {
		if (relationship.kind !== 'request_tool' && relationship.kind !== 'dispatch_tool') continue;
		if (relationship.from_id === null || relationship.to_id === null) continue;
		if (atMs !== null && (relationship.atMs === null || relationship.atMs > atMs)) continue;
		const fromActivity = dataset.activities.get(relationship.from_id);
		const toActivity = dataset.activities.get(relationship.to_id);
		if (!fromActivity || !toActivity) continue;
		const agentKey = maps.keyOfActor.get(fromActivity.actor_id);
		const toolKey = maps.keyOfActor.get(toActivity.actor_id);
		if (agentKey === undefined || toolKey === undefined) continue;
		addPair(pairs, agentKey, toolKey);
	}
	return pairs;
}

function eventPairsInWindow(
	dataset: FlowDataset,
	maps: ActorKeyMaps,
	atMs: number | null
): Map<string, [string, string]> {
	const pairs = new Map<string, [string, string]>();
	for (const activity of dataset.activities.values()) {
		if (activity.atMs === null) continue;
		if (atMs !== null && activity.atMs > atMs) continue;
		const actor = dataset.actors.get(activity.actor_id);
		if (!actor) continue;
		const chip = chipFor(actor, activity);
		if (chip === null) continue;
		const targetId = targetActorIdFor(dataset, activity, maps.coordinatorId);
		if (targetId === null) continue;
		const targetKey = maps.keyOfActor.get(targetId);
		if (targetKey === undefined) continue;
		addPair(pairs, chip, targetKey);
	}
	return pairs;
}

export function deriveConnections(
	dataset: FlowDataset,
	atMs: number,
	maps: ActorKeyMaps
): DerivedConnections {
	const wholeCalls = callPairsInWindow(dataset, maps, null);
	const wholeEvents = eventPairsInWindow(dataset, maps, null);
	if (wholeCalls.size + wholeEvents.size <= MAX_WINDOW_PAIRS) {
		return {
			calls: [...wholeCalls.values()],
			events: [...wholeEvents.values()],
			momentFallback: false
		};
	}
	const momentCalls = callPairsInWindow(dataset, maps, atMs);
	const momentEvents = eventPairsInWindow(dataset, maps, atMs);
	return {
		calls: [...momentCalls.values()],
		events: [...momentEvents.values()],
		momentFallback: true
	};
}

function capitalize(word: string): string {
	return word.length ? word[0]!.toUpperCase() + word.slice(1) : word;
}

/** A running time on a chip: minutes and hours only, so the line fits beside the agent's number. */
function runningSub(ms: number | null): string {
	const minutes = ms === null ? 0 : Math.floor(ms / 60_000);
	if (minutes < 1) return 'RUNNING';
	if (minutes < 60) return `RUNNING ${minutes}M`;
	return `RUNNING ${Math.floor(minutes / 60)}H ${minutes % 60}M`;
}

function agentChipContent(
	dataset: FlowDataset,
	identity: FlowAgentIdentity,
	atMs: number,
	evidence: AgentStatusEvidence | undefined,
	nowMs: number
): { sub: string; state: NodeState; status: AgentLiveStatus } {
	const view = agentStatusAt(dataset, identity, evidence, atMs, nowMs);
	switch (view.status) {
		case 'not_matched':
			return { sub: 'NOT RESOLVED', state: 'pending', status: view.status };
		case 'active':
			return {
				sub: runningSub(view.startMs === null ? null : nowMs - view.startMs),
				state: 'busy',
				status: view.status
			};
		case 'failed':
			return {
				sub: view.errorStatusCode === null ? 'FAILED' : `ERR ${view.errorStatusCode}`,
				state: 'error',
				status: view.status
			};
		case 'finished': {
			const recent = view.endMs !== null && atMs - view.endMs <= RECENT_EVENT_WINDOW_MS;
			return {
				sub: view.endMs === null ? 'DONE' : `DONE ${formatLocalClock(view.endMs)}`,
				state: recent ? 'recent' : 'quiet',
				status: view.status
			};
		}
		case 'stalled':
			return { sub: 'NO ANSWER', state: 'quiet', status: view.status };
		default:
			// No label on the node while the results load: the column head says so once.
			return { sub: '', state: 'quiet', status: view.status };
	}
}

function chipFiredRecently(dataset: FlowDataset, atMs: number, target: MikeChip): boolean {
	for (const activity of dataset.activities.values()) {
		if (activity.atMs === null || activity.atMs > atMs) continue;
		const sinceFired = atMs - activity.atMs;
		if (sinceFired < 0 || sinceFired > RECENT_EVENT_WINDOW_MS) continue;
		const actor = dataset.actors.get(activity.actor_id);
		if (!actor) continue;
		if (chipFor(actor, activity) === target) return true;
	}
	return false;
}

const SERVICE_NAME: Readonly<Record<MikeChip, string>> = {
	r_capture: 'CAPTURE',
	filters: 'FILTERS',
	composer: 'COMPOSER',
	inject: 'INJECT',
	compress: 'COMPRESS',
	s_capture: 'CAPTURE',
	intercept: 'INTERCEPT',
	analyzers: 'ANALYZERS',
	extract: 'EXTRACT',
	persist: 'PERSIST',
	judge: 'JUDGE',
	verifier: 'VERIFIER',
	embed: 'EMBED',
	mailbox: 'MAILBOX',
	upkeep: 'UPKEEP'
};

function serviceIcon(key: MikeChip): IconKey {
	return key === 'r_capture' || key === 's_capture' ? 'capture' : (key as IconKey);
}

function serviceVisualState(key: MikeChip): 'busy' | 'response' | 'hot' {
	if ((REQUEST_VISUAL as readonly string[]).includes(key)) return 'busy';
	if ((RESPONSE_VISUAL as readonly string[]).includes(key)) return 'response';
	return 'hot';
}

function firingRuleCount(dataset: FlowDataset): number | null {
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'manifest_stages' || activity.metadata.stage !== 'filter') continue;
		if (activity.metadata.firing_rule_count != null) return activity.metadata.firing_rule_count;
	}
	return null;
}

function serviceChipContent(
	dataset: FlowDataset,
	atMs: number,
	key: MikeChip,
	lessonInjectionsSoFar: number,
	messagesQueued: number
): { sub: string; state: NodeState } {
	const lit = chipFiredRecently(dataset, atMs, key);
	const state: NodeState = lit ? serviceVisualState(key) : 'quiet';
	if (key === 'r_capture') return { sub: 'ORIGINAL', state };
	if (key === 's_capture') return { sub: 'RESPONSE', state };
	if (key === 'filters') {
		const n = firingRuleCount(dataset);
		return { sub: n === null ? 'IDLE' : `${n} RULES`, state };
	}
	if (key === 'inject')
		return { sub: lessonInjectionsSoFar > 0 ? `${lessonInjectionsSoFar} LESSONS` : 'IDLE', state };
	if (key === 'mailbox')
		return { sub: messagesQueued > 0 ? `${messagesQueued} MSG` : 'IDLE', state };
	return { sub: 'IDLE', state };
}

const TOOL_IDLE_SUB: Readonly<Record<'shell' | 'files' | 'browser' | 'mike' | 'xmcp', string>> = {
	shell: 'BASH',
	files: 'READ · EDIT · WRITE',
	browser: 'COMPUTER USE',
	mike: 'LOCAL',
	xmcp: 'REMOTE'
};
const TOOL_ICON: Readonly<Record<'shell' | 'files' | 'browser' | 'mike' | 'xmcp', IconKey>> = {
	shell: 'shell',
	files: 'files',
	browser: 'browser',
	mike: 'mcp',
	xmcp: 'mcp'
};

function otherMcpServer(dataset: FlowDataset, roles: ReadonlyMap<string, FlowRole>): string | null {
	for (const actor of dataset.actors.values()) {
		const role = roles.get(actor.id);
		if (role && role.startsWith('other-mcp:')) return role.slice('other-mcp:'.length);
	}
	return null;
}

function toolFamilyForCounts(
	key: 'shell' | 'files' | 'browser' | 'mike' | 'xmcp',
	server: string | null
): string {
	if (key === 'mike') return 'mike-mcp';
	if (key === 'xmcp') return server ?? 'xmcp';
	return key;
}

export function buildBoardLayout(dataset: FlowDataset, opts: BoardLayoutOpts): BoardLayoutResult {
	const maps = buildActorKeyMaps(dataset);
	const { roles, agentIdentities, peerId } = maps;
	const { atMs, collapsed, stageW } = opts;
	const counts = buildCounts(dataset, atMs);
	const chips: LayoutChip[] = [];
	const push = (chip: Omit<LayoutChip, 'since'> & { since?: number | null }): void =>
		void chips.push({ since: null, ...chip });
	const bornOf = (identity: FlowAgentIdentity): number | null =>
		bornAtMs(dataset, identity.dispatchActorId ?? identity.workerActorIds[0]!);
	const bornBy = (since: number | null): boolean => since !== null && since <= atMs;
	const earliestOf = (ids: readonly string[]): number | null =>
		ids.reduce<number | null>((min, id) => {
			const born = bornAtMs(dataset, id);
			return born !== null && (min === null || born < min) ? born : min;
		}, null);

	const anthropicOpen = anyOpenCaptureCount(dataset, atMs);
	const upstreamBusy = anthropicOpen > 0;
	push({
		key: 'model',
		kind: 'outside',
		icon: 'model',
		x: OUT_X,
		y: 80,
		w: OUT_W,
		h: 48,
		name: 'Anthropic',
		sub: upstreamBusy ? `${anthropicOpen} IN FLIGHT` : 'MODEL API',
		state: upstreamBusy ? 'busy' : 'quiet'
	});
	const routerBusy =
		chipFiredRecently(dataset, atMs, 'judge') || chipFiredRecently(dataset, atMs, 'verifier');
	push({
		key: 'openrouter',
		kind: 'outside',
		icon: 'router',
		x: OUT_X,
		y: 208,
		w: OUT_W,
		h: 48,
		name: 'OpenRouter',
		sub: 'JUDGE · STEERER LLM',
		state: routerBusy ? 'busy' : 'quiet'
	});
	const embedBusy = chipFiredRecently(dataset, atMs, 'embed');
	push({
		key: 'ollama',
		kind: 'outside',
		icon: 'embed',
		x: OUT_X,
		y: 336,
		w: OUT_W,
		h: 48,
		name: 'Ollama',
		sub: 'NOMIC-EMBED-TEXT',
		state: embedBusy ? 'busy' : 'quiet'
	});
	const internetOpen = openInternetCalls(dataset, roles, atMs);
	push({
		key: 'internet',
		kind: 'outside',
		icon: 'internet',
		x: OUT_X,
		y: 464,
		w: OUT_W,
		h: 48,
		name: 'Internet',
		sub: internetOpen > 0 ? `${internetOpen} IN FLIGHT` : 'WEB · SEARCH · MCP',
		state: internetOpen > 0 ? 'busy' : 'quiet'
	});

	const REQ_X = STRIP_X + 22;
	const RES_X = REQ_X + SVC_W + 8;
	/** The background nodes start at the same left edge as the request column above them. */
	const BG_X = REQ_X;
	REQUEST_VISUAL.forEach((key, i) => {
		const content = serviceChipContent(
			dataset,
			atMs,
			key,
			counts.lessonInjectionsSoFar,
			counts.messagesQueued
		);
		push({
			key,
			kind: 'service',
			icon: serviceIcon(key),
			x: REQ_X,
			y: 100 + i * 52,
			w: SVC_W,
			h: SVC_H,
			name: SERVICE_NAME[key],
			...content
		});
	});
	RESPONSE_VISUAL.forEach((key, i) => {
		const content = serviceChipContent(
			dataset,
			atMs,
			key,
			counts.lessonInjectionsSoFar,
			counts.messagesQueued
		);
		push({
			key,
			kind: 'service',
			icon: serviceIcon(key),
			x: RES_X,
			y: 100 + i * 52,
			w: SVC_W,
			h: SVC_H,
			name: SERVICE_NAME[key],
			...content
		});
	});
	BACKGROUND_VISUAL.forEach((key, i) => {
		const content = serviceChipContent(
			dataset,
			atMs,
			key,
			counts.lessonInjectionsSoFar,
			counts.messagesQueued
		);
		push({
			key,
			kind: 'service',
			icon: serviceIcon(key),
			x: BG_X,
			y: BACKGROUND_HEAD_Y + SECTION_LABEL_H + SECTION_GAP + i * 52,
			w: SVC_W,
			h: SVC_H,
			name: SERVICE_NAME[key],
			...content
		});
	});

	const runState = sessionRunStateAt(dataset, opts.agentEvidence, atMs, opts.nowMs ?? atMs);
	push({
		key: 'coord',
		kind: 'session',
		icon: 'session',
		x: S_NODE_X,
		y: 100,
		w: S_NODE_W,
		h: 68,
		name: opts.sessionName || `Session ${shortSessionId(dataset.sessionId)}`,
		sub: runState.label.toUpperCase(),
		state: runState.kind === 'idle' ? 'quiet' : 'busy'
	});
	const peerRecent = peerId !== null && peerSentRecently(dataset, peerId, atMs);
	const peerSince =
		peerId !== null ? (bornAtMs(dataset, peerId) ?? Number.POSITIVE_INFINITY) : null;
	if (peerId !== null)
		push({
			key: 'peer',
			kind: 'peer',
			icon: 'peer',
			x: S_NODE_X,
			y: 180,
			w: S_NODE_W,
			h: 48,
			name: `Peer ${peerId.slice(-8)}`,
			sub: peerRecent ? 'RECENT' : 'IDLE',
			state: peerRecent ? 'recent' : 'quiet',
			since: peerSince
		});
	const sideGroup = buildGroups(dataset).find((g) => g.key === 'sidecars') ?? null;
	const sideTotal = sideGroup ? [...sideGroup.counts.values()].reduce((a, b) => a + b, 0) : 0;
	const sideSince = sideGroup
		? (earliestOf(sideGroup.memberIds) ?? Number.POSITIVE_INFINITY)
		: null;
	if (sideGroup)
		push({
			key: 'side',
			kind: 'group',
			icon: 'group',
			x: S_NODE_X,
			y: 244,
			w: S_NODE_W,
			h: 48,
			name: 'Sidecars',
			sub: `${sideTotal} · ${sideGroup.memberIds.length} CLASSES`,
			state: 'quiet',
			since: sideSince
		});
	push({
		key: 'term',
		kind: 'terminal',
		icon: 'terminal',
		x: S_NODE_X,
		y: TERM_HEAD_Y + SECTION_LABEL_H + SECTION_GAP,
		w: S_NODE_W,
		h: 48,
		name: 'Terminal · claude',
		sub: 'OPERATOR',
		state: 'plain'
	});

	// Three rows are reserved (nine agents join without moving anything); the tools section follows the
	// agents' own last row from there, not a block of eight.
	const rows = Math.max(MIN_AGENT_ROWS, Math.ceil(agentIdentities.length / COLS));
	const agentSince = agentIdentities.map((identity) => bornOf(identity));
	const bornAgents = agentIdentities.filter((_identity, i) => bornBy(agentSince[i]!));
	const nowMs = opts.nowMs ?? atMs;
	const chipOf = (identity: FlowAgentIdentity): ReturnType<typeof agentChipContent> =>
		agentChipContent(dataset, identity, atMs, opts.agentEvidence?.get(identity.key), nowMs);
	let runningAgents = 0;
	let failedAgents = 0;
	let doneAgents = 0;
	let checkingAgents = 0;
	const tally = (status: AgentLiveStatus): void => {
		if (status === 'checking') checkingAgents += 1;
		else if (status === 'active') runningAgents += 1;
		else if (status === 'failed') failedAgents += 1;
		else if (status === 'finished') doneAgents += 1;
	};
	if (collapsed) {
		bornAgents.forEach((identity) => tally(chipOf(identity).status));
		const firstBorn = agentSince.reduce<number | null>(
			(min, born) => (born !== null && (min === null || born < min) ? born : min),
			null
		);
		push({
			key: 'agents',
			kind: 'group',
			icon: 'agent',
			x: A_X + 16,
			y: AY0,
			w: A_W - 32,
			h: 40,
			name: 'Agents',
			sub: [
				`${runningAgents} RUNNING`,
				doneAgents > 0 ? `${doneAgents} DONE` : null,
				failedAgents > 0 ? `${failedAgents} FAILED` : null
			]
				.filter((part) => part !== null)
				.join(' · '),
			state: runningAgents > 0 ? 'busy' : 'quiet',
			since: firstBorn ?? Number.POSITIVE_INFINITY
		});
	} else {
		agentIdentities.forEach((identity, i) => {
			const c = i % COLS;
			const r = Math.floor(i / COLS);
			const { sub, state, status } = chipOf(identity);
			const numbered = /^(.*) · (\d+)$/.exec(identity.label);
			const since = agentSince[i]!;
			if (bornBy(since)) tally(status);
			push({
				key: `w${i}`,
				kind: 'agent',
				icon: 'agent',
				x: AX0 + c * PITCH_X,
				y: AY0 + r * PITCH_Y,
				w: CW,
				h: CH,
				name: numbered ? numbered[1]! : identity.label,
				sub: numbered ? (sub === '' ? `#${numbered[2]}` : `#${numbered[2]} · ${sub}`) : sub,
				state,
				since: since ?? Number.POSITIVE_INFINITY
			});
		});
	}
	const gridBottom = collapsed ? AY0 + 40 : AY0 + (rows - 1) * PITCH_Y + CH;
	const toolHeadY = gridBottom + 22;
	/** The connector lanes start 24px below the section label, so no line runs through its text. */
	const bandY0 = toolHeadY + 24;
	const toolsY = bandY0 + 8 * PITCH + 10;

	const server = otherMcpServer(dataset, roles);
	const toolOpen = (family: 'shell' | 'files' | 'browser' | 'mike' | 'xmcp'): number =>
		counts.openToolCallsByFamily.get(toolFamilyForCounts(family, server)) ?? 0;
	const toolSince = new Map<string, number>();
	for (const [actorId, key] of maps.keyOfActor) {
		if (!TOOL_CHIP_KEYS.has(key)) continue;
		const born = bornAtMs(dataset, actorId);
		if (born === null) continue;
		const known = toolSince.get(key);
		if (known === undefined || born < known) toolSince.set(key, born);
	}
	let toolsShown = 0;
	const toolChip = (
		key: 'shell' | 'files' | 'browser' | 'mike' | 'xmcp',
		x: number,
		y: number,
		name: string
	): void => {
		const n = toolOpen(key);
		const since = toolSince.get(key) ?? Number.POSITIVE_INFINITY;
		if (since <= atMs) toolsShown += 1;
		push({
			key,
			kind: 'tool',
			icon: TOOL_ICON[key],
			x,
			y,
			w: TOOL_W,
			h: TOOL_H,
			name,
			sub: n > 0 ? `${n} IN FLIGHT` : TOOL_IDLE_SUB[key],
			state: n > 0 ? 'busy' : 'quiet',
			since
		});
	};
	toolChip('shell', AX0 - 12, toolsY, 'Shell');
	toolChip('files', AX0 - 12 + TOOL_PITCH_X, toolsY, 'Files');
	toolChip('browser', AX0 - 12 + 2 * TOOL_PITCH_X, toolsY, 'Browser');
	toolChip('mike', AX0 - 12 + TOOL_PITCH_X / 2, toolsY + TOOL_ROW_Y, 'Mike MCP');
	toolChip(
		'xmcp',
		AX0 - 12 + 1.5 * TOOL_PITCH_X,
		toolsY + TOOL_ROW_Y,
		server ? `${capitalize(server)} MCP` : 'Other MCP'
	);

	const upkeepChip = chips.find((c) => c.key === 'upkeep')!;
	const footY = Math.max(toolsY + TOOL_ROW_Y + TOOL_H + 18, upkeepChip.y + upkeepChip.h + 12);
	const H = Math.max(footY + FOOT_PAD, 640);

	const selectedActorId = opts.selected;
	const selectedKey =
		selectedActorId === null ? null : (maps.keyOfActor.get(selectedActorId) ?? null);
	const chipsWithSelection = chips.map((chip) =>
		selectedKey !== null && chip.key === selectedKey
			? { ...chip, state: 'selected' as const }
			: chip
	);

	const chipRects: ChipRect[] = chipsWithSelection.map((c) => ({
		key: c.key,
		kind: c.kind,
		x: c.x,
		y: c.y,
		w: c.w,
		h: c.h
	}));
	const strip: StripLayout = {
		x: STRIP_X,
		w: STRIP_W,
		spineReq: STRIP_X + 10,
		spineRes: STRIP_X + 22 + SVC_W + 4,
		spineReqR: STRIP_X + STRIP_W - 8,
		spineResR: STRIP_X + STRIP_W - 11,
		spineEvt: STRIP_X + 4,
		floorReq: 349,
		floorRes: 346,
		evtY: 59
	};
	const grid: GridLayout = {
		cols: COLS,
		rows,
		pitchX: PITCH_X,
		pitchY: PITCH_Y,
		x0: AX0,
		y0: AY0,
		columnX: A_X,
		columnW: A_W
	};
	const normalize = (
		pairs: ReadonlyArray<readonly [string, string]>
	): Array<readonly [string, string]> => {
		if (!collapsed) return pairs.slice();
		const seen = new Map<string, [string, string]>();
		for (const [a, b] of pairs) {
			const na = /^w\d+$/.test(a) ? 'agents' : a;
			const nb = /^w\d+$/.test(b) ? 'agents' : b;
			seen.set(`${na}\u0000${nb}`, [na, nb]);
		}
		return [...seen.values()];
	};
	const fallbackAgentKey = collapsed
		? 'agents'
		: agentIdentities.length
			? `w${agentIdentities.length - 1}`
			: undefined;
	const routerSelected = collapsed ? 'agents' : (selectedKey ?? fallbackAgentKey);

	const input: BoardInput = {
		stageW,
		stageH: H,
		strip,
		outsideX: OUT_X,
		chips: chipRects,
		grid,
		collapsed,
		selected: routerSelected,
		calls: normalize(opts.calls),
		events: normalize(opts.events),
		mikeOut: opts.mikeOut,
		bandY0,
		footY
	};

	const agentCounts = agentCountSummary(bornAgents, dispatchesLoaded(dataset));
	const columnDefs: Array<Omit<ColumnSpec, 'bottom'>> = [
		{
			key: 'session',
			label: 'SESSION',
			x: S_X,
			w: S_W,
			count:
				1 +
				(peerSince !== null && peerSince <= atMs ? 1 : 0) +
				(sideSince !== null && sideSince <= atMs ? 1 : 0),
			summary: runState.ownOpen > 0 ? `${runState.ownOpen} IN FLIGHT` : undefined,
			state: runState.kind === 'idle' ? 'quiet' : 'busy'
		},
		{
			key: 'agents',
			label: agentCounts.label,
			x: A_X,
			w: A_W,
			count: agentCounts.count,
			note:
				[agentCounts.note, checkingAgents > 0 ? '· CHECKING RESULTS' : null]
					.filter((part) => part !== null && part !== undefined)
					.join(' ') || undefined,
			summary:
				runningAgents > 0
					? `${runningAgents} RUNNING${failedAgents > 0 ? ` · ${failedAgents} FAILED` : ''}`
					: undefined,
			state: runningAgents > 0 ? 'busy' : 'quiet',
			control: agentIdentities.length === 0 ? 'none' : collapsed ? 'expand' : 'collapse'
		},
		{ key: 'strip', label: 'MIKE · PROXY · THE BOUNDARY', x: STRIP_X, w: STRIP_W },
		{ key: 'outside', label: 'OUTSIDE THE BOUNDARY', x: OUT_X, w: OUT_W, count: 4 }
	];
	const totalToolsOpen = (['shell', 'files', 'browser', 'mike', 'xmcp'] as const).reduce(
		(sum, k) => sum + toolOpen(k),
		0
	);
	const toolsAreLoaded = toolsLoaded(dataset);
	const sections: SectionSpec[] = [
		{ key: 'terminal', columnKey: 'session', label: 'TERMINAL', y: TERM_HEAD_Y },
		{
			key: 'tools',
			columnKey: 'agents',
			label: 'TOOLS · COMPUTER USE · MCP SERVERS',
			y: toolHeadY,
			inset: 14,
			count: toolsAreLoaded ? toolsShown : undefined,
			summary: !toolsAreLoaded
				? 'NOT LOADED'
				: totalToolsOpen > 0
					? `${totalToolsOpen} IN FLIGHT`
					: undefined,
			state: toolsAreLoaded && totalToolsOpen > 0 ? 'busy' : 'quiet'
		},
		{ key: 'background', columnKey: 'strip', label: 'BACKGROUND · SCHEDULED', y: BACKGROUND_HEAD_Y }
	];

	const columns: ColumnSpec[] = columnDefs.map((column) => {
		const inColumn = (x: number): boolean => x >= column.x && x < column.x + column.w;
		let lowest = COLUMN_HEAD_H;
		for (const chip of chipsWithSelection) {
			if (inColumn(chip.x)) lowest = Math.max(lowest, chip.y + chip.h);
		}
		for (const section of sections) {
			if (section.columnKey === column.key) lowest = Math.max(lowest, section.y + SECTION_LABEL_H);
		}
		return { ...column, bottom: Math.min(H, lowest + FOOT_PAD) };
	});

	return {
		input,
		chips: chipsWithSelection,
		columns,
		sections,
		H,
		keyOfActor: maps.keyOfActor,
		actorOfKey: maps.actorOfKey
	};
}

function anyOpenCaptureCount(dataset: FlowDataset, atMs: number): number {
	let open = 0;
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'requests' || activity.time_semantics !== 'capture_interval') continue;
		if (activity.atMs === null || activity.atMs > atMs) continue;
		const closed = activity.endedAtMs !== null && activity.endedAtMs <= atMs;
		if (!closed && openRequestIsLive(activity.atMs, atMs)) open += 1;
	}
	return open;
}

function peerSentRecently(dataset: FlowDataset, peerId: string, atMs: number): boolean {
	for (const activity of dataset.activities.values()) {
		if (activity.actor_id !== peerId || !isMessageDelivery(activity)) continue;
		if (activity.atMs === null || activity.atMs > atMs) continue;
		if (atMs - activity.atMs <= RECENT_EVENT_WINDOW_MS) return true;
	}
	return false;
}

function openInternetCalls(
	dataset: FlowDataset,
	roles: ReadonlyMap<string, FlowRole>,
	atMs: number
): number {
	const resultedWireIds = new Set<string>();
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'results' || activity.atMs === null || activity.atMs > atMs) continue;
		const wireId = activity.metadata.wire_tool_use_id;
		if (wireId !== null) resultedWireIds.add(wireId);
	}
	let n = 0;
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'tools' || activity.atMs === null || activity.atMs > atMs) continue;
		const wireId = activity.metadata.wire_tool_use_id;
		if (wireId !== null && resultedWireIds.has(wireId)) continue;
		const actor = dataset.actors.get(activity.actor_id);
		if (!actor) continue;
		const role = roles.get(actor.id);
		const isInternet =
			role === 'local-tools'
				? toolFamilyOf(actor.label) === 'browser'
				: role?.startsWith('other-mcp:');
		if (isInternet) n += 1;
	}
	return n;
}
