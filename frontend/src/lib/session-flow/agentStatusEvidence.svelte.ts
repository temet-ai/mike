import { SvelteMap } from 'svelte/reactivity';
import { loadSessionToolUses } from '$lib/stores/cache/sessionToolUses.svelte';
import { isSidecarOrigin } from '$lib/turn-origins';
import { dispatchResultIsAnswer, type AgentStatusEvidence } from './agentDetail';
import { requestDetailCached } from './agentUsageFetch';
import { dispatchActivityOf, type FlowAgentIdentity } from './grouping';
import type { FlowDataset } from './types';

/** Side calls run alongside an agent's own requests; this many newest requests are read to find its own. */
const OWN_REQUEST_LOOKBACK = 8;

interface OwnRequest {
	id: number;
	endedAtMs: number | null;
}

function requestsNewestFirst(dataset: FlowDataset, actorIds: readonly string[]): OwnRequest[] {
	const wanted = new Set(actorIds);
	const out: OwnRequest[] = [];
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'requests' || activity.time_semantics !== 'capture_interval') continue;
		if (!wanted.has(activity.actor_id)) continue;
		const id = Number(activity.source?.request_id ?? NaN);
		if (Number.isFinite(id)) out.push({ id, endedAtMs: activity.endedAtMs });
	}
	return out.sort((a, b) => b.id - a.id);
}

async function loadEvidence(
	dataset: FlowDataset,
	identity: FlowAgentIdentity,
	requests: readonly OwnRequest[]
): Promise<AgentStatusEvidence> {
	let failed = false;
	let resultIsFinal = false;
	const wireId = identity.dispatchActorId
		? (dispatchActivityOf(dataset, identity.dispatchActorId)?.metadata.wire_tool_use_id ?? null)
		: null;
	if (wireId !== null) {
		const rows = await loadSessionToolUses(dataset.sessionId);
		const row = rows.find((r) => r.tool_id === wireId);
		if (row?.result) {
			failed = row.result.is_error;
			resultIsFinal = !failed && dispatchResultIsAnswer(row);
		}
	}
	let lastOwn: AgentStatusEvidence['lastOwn'] = null;
	for (const request of requests.slice(0, OWN_REQUEST_LOOKBACK)) {
		const detail = await requestDetailCached(request.id);
		if (isSidecarOrigin(detail.turn_origin)) continue;
		lastOwn = {
			requestId: request.id,
			stopReason: detail.stop_reason,
			endedAtMs: detail.completed_at ? Date.parse(detail.completed_at) : null
		};
		break;
	}
	return { failed, resultIsFinal, lastOwn };
}

/**
 * How each agent's work ended, read from the capture for the board's chips and the agent pane alike.
 * An agent is read again whenever its newest request changes or ends.
 */
export function createAgentStatusEvidence() {
	const evidence = new SvelteMap<string, AgentStatusEvidence>();
	// eslint-disable-next-line svelte/prefer-svelte-reactivity -- plain bookkeeping of what was last read, never read reactively
	const readFor = new Map<string, string>();
	let sessionId: string | null = null;

	function sync(dataset: FlowDataset, identities: readonly FlowAgentIdentity[]): void {
		if (dataset.sessionId !== sessionId) {
			sessionId = dataset.sessionId;
			evidence.clear();
			readFor.clear();
		}
		for (const identity of identities) {
			if (identity.pending) continue;
			const requests = requestsNewestFirst(dataset, identity.workerActorIds);
			const newest = requests[0];
			const signature = newest ? `${newest.id}:${newest.endedAtMs ?? 'open'}` : 'none';
			if (readFor.get(identity.key) === signature) continue;
			readFor.set(identity.key, signature);
			const sid = dataset.sessionId;
			loadEvidence(dataset, identity, requests)
				.then((loaded) => {
					if (sessionId !== sid || readFor.get(identity.key) !== signature) return;
					evidence.set(identity.key, loaded);
				})
				.catch(() => {
					if (readFor.get(identity.key) === signature) readFor.delete(identity.key);
				});
		}
	}

	return {
		get evidence(): ReadonlyMap<string, AgentStatusEvidence> {
			return evidence;
		},
		sync
	};
}

export type AgentStatusEvidenceStore = ReturnType<typeof createAgentStatusEvidence>;
