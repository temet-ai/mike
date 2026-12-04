import type { ToolUseDto } from '$lib/types';
import type { FlowDataset } from './types';

export type AgentLiveStatus =
	'active' | 'idle' | 'finished' | 'failed' | 'not_matched' | 'stalled' | 'checking';

/**
 * A request that has been open this long with no end recorded is not shown as in flight: the capture
 * never saw it close, so "running" would claim more than the data says.
 */
export const OPEN_REQUEST_STALE_MS = 10 * 60 * 1000;

/** A flow read this long ago is a record, not the live session: its own server clock stands for now. */
const LIVE_READ_MAX_AGE_MS = 24 * 60 * 60 * 1000;

/**
 * The clock a running agent is measured against. Replaying the past, it is the moment shown. At the live
 * edge it is the wall clock, unless the flow was read so long ago (a stored capture) that the server's
 * clock at the read is the truer now.
 */
export function flowNowMs(atMs: number, frontierMs: number | null, wallMs: number): number {
	if (frontierMs === null || atMs < frontierMs) return atMs;
	const live = wallMs - frontierMs <= LIVE_READ_MAX_AGE_MS;
	return Math.max(atMs, live ? wallMs : frontierMs);
}

/** Whether a request opened at `startMs` still counts as in flight at `nowMs`. */
export function openRequestIsLive(startMs: number | null, nowMs: number): boolean {
	return startMs !== null && nowMs - startMs <= OPEN_REQUEST_STALE_MS;
}

export interface AgentRequestSpan {
	startMs: number | null;
	endMs: number | null;
	open: boolean;
	/** When the newest still-open request started. */
	openSinceMs: number | null;
}

export function agentRequestSpan(
	dataset: FlowDataset,
	actorIds: readonly string[]
): AgentRequestSpan {
	const wanted = new Set(actorIds);
	let startMs: number | null = null;
	let endMs: number | null = null;
	let open = false;
	let openSinceMs: number | null = null;
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'requests') continue;
		if (!wanted.has(activity.actor_id)) continue;
		if (activity.occurredAtMs !== null && (startMs === null || activity.occurredAtMs < startMs)) {
			startMs = activity.occurredAtMs;
		}
		if (activity.endedAtMs !== null && (endMs === null || activity.endedAtMs > endMs)) {
			endMs = activity.endedAtMs;
		}
		if (activity.lifecycle === 'started' && activity.endedAtMs === null) {
			open = true;
			const at = activity.occurredAtMs;
			if (at !== null && (openSinceMs === null || at > openSinceMs)) openSinceMs = at;
		}
	}
	return { startMs, endMs, open, openSinceMs };
}

/** What the capture says about how an agent's work ended; loaded per agent, outside the flow dataset. */
export interface AgentStatusEvidence {
	/** The dispatch's tool result is an error. */
	failed: boolean;
	/** The dispatch's tool result is the agent's own answer (a foreground run), not a launch notice. */
	resultIsFinal: boolean;
	/** The agent's newest request that is its own work, not a side call, and how it ended. */
	lastOwn: { requestId: number; stopReason: string | null; endedAtMs: number | null } | null;
}

export interface AgentStatusView {
	status: AgentLiveStatus;
	/** When its first request started. */
	startMs: number | null;
	/** When its own work last ended: the answer for a finished agent. */
	endMs: number | null;
	/** A request open at the moment shown, and when it started. */
	open: boolean;
	openSinceMs: number | null;
	/** The HTTP status of the failed request that ended its work, when it ended on an error. */
	errorStatusCode: number | null;
}

interface AgentRequestsAt {
	startMs: number | null;
	endMs: number | null;
	open: boolean;
	openSinceMs: number | null;
	/** A request of the agent starts after the moment shown: it was still working then. */
	workedLater: boolean;
	/** Its newest request came back as an error. */
	newestFailed: boolean;
	newestStatusCode: number | null;
}

function agentRequestsAt(
	dataset: FlowDataset,
	actorIds: readonly string[],
	atMs: number
): AgentRequestsAt {
	const wanted = new Set(actorIds);
	const out: AgentRequestsAt = {
		startMs: null,
		endMs: null,
		open: false,
		openSinceMs: null,
		workedLater: false,
		newestFailed: false,
		newestStatusCode: null
	};
	let newestStart: number | null = null;
	let newestOpen = false;
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'requests' || activity.time_semantics !== 'capture_interval') continue;
		if (!wanted.has(activity.actor_id)) continue;
		const at = activity.occurredAtMs;
		if (at === null) continue;
		if (at > atMs) {
			out.workedLater = true;
			continue;
		}
		if (out.startMs === null || at < out.startMs) out.startMs = at;
		const ended = activity.endedAtMs;
		const open = ended === null || ended > atMs;
		if (!open && (out.endMs === null || ended > out.endMs)) out.endMs = ended;
		if (newestStart === null || at >= newestStart) {
			newestStart = at;
			newestOpen = open;
			out.newestFailed = !open && activity.outcome === 'error';
			out.newestStatusCode = activity.metadata.status_code;
		}
	}
	// A request left without an end counts as open only while it is the newest: a later request means
	// the agent went on working and the capture simply never saw that one close.
	if (newestOpen) {
		out.open = true;
		out.openSinceMs = newestStart;
	}
	return out;
}

/**
 * The one status an agent has on the board and in its pane, at `atMs`.
 *
 * Running: a request of its own is open, it made a request after `atMs`, or its last own request ended
 * in a tool call less than ten minutes before `nowMs` (its tool is still working). Finished: its last
 * own request ended its turn, or a foreground dispatch returned its answer. No answer: the last own
 * request ended in a tool call longer ago than that, or a request was left open that long.
 * `nowMs` is the wall clock when the board shows the live edge, and `atMs` when it replays the past.
 */
export function agentStatusAt(
	dataset: FlowDataset,
	identity: { readonly pending: boolean; readonly workerActorIds: readonly string[] },
	evidence: AgentStatusEvidence | undefined,
	atMs: number,
	nowMs: number = atMs
): AgentStatusView {
	const requests = agentRequestsAt(dataset, identity.workerActorIds, atMs);
	const view = (
		status: AgentLiveStatus,
		endMs: number | null = requests.endMs
	): AgentStatusView => ({
		status,
		startMs: requests.startMs,
		endMs,
		open: requests.open,
		openSinceMs: requests.openSinceMs,
		errorStatusCode: status === 'failed' ? requests.newestStatusCode : null
	});
	if (identity.pending) return view('not_matched');
	if (requests.open)
		return view(openRequestIsLive(requests.openSinceMs, nowMs) ? 'active' : 'stalled');
	if (requests.workedLater) return view('active');
	if (requests.newestFailed || evidence?.failed) return view('failed');
	if (evidence === undefined) return view('checking');
	const lastOwn = evidence.lastOwn;
	const ownEnd = lastOwn?.endedAtMs ?? requests.endMs;
	if (evidence.resultIsFinal || lastOwn?.stopReason === 'end_turn') return view('finished', ownEnd);
	if (ownEnd !== null && nowMs - ownEnd <= OPEN_REQUEST_STALE_MS) return view('active', ownEnd);
	return view(requests.startMs === null ? 'not_matched' : 'stalled', ownEnd);
}

export function agentModels(dataset: FlowDataset, actorIds: readonly string[]): string[] {
	const wanted = new Set(actorIds);
	const models = new Set<string>();
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'requests') continue;
		if (!wanted.has(activity.actor_id)) continue;
		if (activity.metadata.model !== null) models.add(activity.metadata.model);
	}
	return [...models].sort();
}

export function agentCostUsd(dataset: FlowDataset, actorIds: readonly string[]): number | null {
	const wanted = new Set(actorIds);
	let total = 0;
	let any = false;
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'requests') continue;
		if (!wanted.has(activity.actor_id)) continue;
		if (activity.metadata.cost_usd !== null) {
			total += activity.metadata.cost_usd;
			any = true;
		}
	}
	return any ? total : null;
}

export interface ToolCallCount {
	name: string;
	count: number;
}

export function toolCallCountsByName(
	rows: readonly ToolUseDto[],
	requestIds: ReadonlySet<number>
): ToolCallCount[] {
	const counts = new Map<string, number>();
	for (const row of rows) {
		if (!requestIds.has(row.request_id)) continue;
		counts.set(row.tool_name, (counts.get(row.tool_name) ?? 0) + 1);
	}
	return [...counts.entries()]
		.map(([name, count]) => ({ name, count }))
		.sort((a, b) => b.count - a.count || a.name.localeCompare(b.name));
}

const ASYNC_LAUNCH_PREFIX = 'Async agent launched';

/** The text blocks of a tool result's content, joined. */
export function resultContentText(content: unknown): string | null {
	if (content === undefined || content === null) return null;
	if (typeof content === 'string') return content;
	if (!Array.isArray(content)) return null;
	const texts: string[] = [];
	for (const block of content) {
		if (block && typeof block === 'object') {
			const text = (block as Record<string, unknown>).text;
			if (typeof text === 'string') texts.push(text);
		}
	}
	return texts.length > 0 ? texts.join('\n\n') : null;
}

/**
 * A foreground dispatch returns the agent's own answer as the tool result. A background one returns
 * only a launch notice; its answer arrives later as a task notification.
 */
export function dispatchResultIsAnswer(row: ToolUseDto): boolean {
	if (!row.result) return false;
	const input = row.input;
	if (
		input &&
		typeof input === 'object' &&
		(input as Record<string, unknown>).run_in_background === true
	)
		return false;
	const text = resultContentText(row.result.content);
	return !(text !== null && text.trimStart().startsWith(ASYNC_LAUNCH_PREFIX));
}
