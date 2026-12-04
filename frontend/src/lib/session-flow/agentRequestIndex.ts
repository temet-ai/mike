import { buildAgentIdentities, dispatchActivityOf } from './grouping';
import type { FlowDataset } from './types';

/** One agent the session dispatched, as the board shows it. */
export interface AgentRef {
	key: string;
	label: string;
	/** The session request whose answer made the Agent call. */
	dispatchRequestId: number | null;
	/** The Agent call's tool_use id. */
	dispatchToolId: string | null;
}

export interface AgentRequestIndex {
	agents: readonly AgentRef[];
	/** Each request an agent made, by request id: the agent's own requests and its side calls. */
	agentOfRequest: ReadonlyMap<number, AgentRef>;
}

function numericId(raw: string | null | undefined): number | null {
	if (raw === null || raw === undefined) return null;
	const n = Number(raw);
	return Number.isFinite(n) ? n : null;
}

/**
 * Which agent made each request, from the agent's own id on the wire (the flow's worker actors), and
 * which request dispatched each agent (its dispatch row). Never from when the request was made.
 */
export function buildAgentRequestIndex(dataset: FlowDataset): AgentRequestIndex {
	const agents: AgentRef[] = [];
	const refOfActor = new Map<string, AgentRef>();
	for (const identity of buildAgentIdentities(dataset)) {
		const dispatchActor =
			identity.dispatchActorId === null ? undefined : dataset.actors.get(identity.dispatchActorId);
		const dispatchActivity =
			identity.dispatchActorId === null
				? undefined
				: dispatchActivityOf(dataset, identity.dispatchActorId);
		const ref: AgentRef = {
			key: identity.key,
			label: identity.label,
			dispatchRequestId: numericId(
				dispatchActor?.source?.request_id ?? dispatchActivity?.source?.request_id
			),
			dispatchToolId: dispatchActivity?.metadata.wire_tool_use_id ?? null
		};
		agents.push(ref);
		for (const actorId of identity.workerActorIds) refOfActor.set(actorId, ref);
	}
	const agentOfRequest = new Map<number, AgentRef>();
	for (const activity of dataset.activities.values()) {
		if (activity.kind !== 'requests') continue;
		const ref = refOfActor.get(activity.actor_id);
		if (!ref) continue;
		const id = numericId(activity.source?.request_id);
		if (id !== null) agentOfRequest.set(id, ref);
	}
	return { agents, agentOfRequest };
}
