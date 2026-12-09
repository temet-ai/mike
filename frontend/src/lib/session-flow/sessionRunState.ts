import { activitiesOfActor } from './actorActivities';
import { agentStatusAt, openRequestIsLive, type AgentStatusEvidence } from './agentDetail';
import { buildAgentIdentities } from './grouping';
import { mainSessionActorId } from './requestFilter';
import type { FlowDataset } from './types';

/**
 * What the session is doing at a moment: its own main-thread requests in flight, and the agents it
 * dispatched that are still running. The board's session node, a turn row and the metrics tile all
 * read this one result, so they never name the same moment three ways.
 */
export interface SessionRunState {
	/** The session's own requests open at the moment shown (agents' requests are not counted). */
	ownOpen: number;
	/** Agents running at the moment shown, by the one agent status rule (`agentStatusAt`). */
	runningAgentKeys: readonly string[];
	/** `running`: its own request is open; `agents`: only agents are running; `idle`: neither. */
	kind: 'running' | 'agents' | 'idle';
	/** The words every surface shows, in sentence case: "Idle · 2 agents running". */
	label: string;
}

export function agentsRunningLabel(count: number): string {
	return `${count} ${count === 1 ? 'agent' : 'agents'} running`;
}

export function runStateLabel(ownOpen: number, agentsRunning: number): string {
	const own = ownOpen > 0 ? `${ownOpen} in flight` : 'Idle';
	return agentsRunning > 0 ? `${own} · ${agentsRunningLabel(agentsRunning)}` : own;
}

export function sessionRunStateAt(
	dataset: FlowDataset,
	evidence: ReadonlyMap<string, AgentStatusEvidence> | undefined,
	atMs: number,
	nowMs: number = atMs
): SessionRunState {
	const coordinatorId = mainSessionActorId(dataset);
	let ownOpen = 0;
	if (coordinatorId !== null)
		for (const activity of activitiesOfActor(dataset, coordinatorId)) {
			if (activity.kind !== 'requests' || activity.time_semantics !== 'capture_interval') continue;
			if (activity.atMs === null || activity.atMs > atMs) continue;
			const closed = activity.endedAtMs !== null && activity.endedAtMs <= atMs;
			if (!closed && openRequestIsLive(activity.atMs, atMs)) ownOpen += 1;
		}
	const runningAgentKeys: string[] = [];
	for (const identity of buildAgentIdentities(dataset)) {
		const view = agentStatusAt(dataset, identity, evidence?.get(identity.key), atMs, nowMs);
		if (view.status === 'active') runningAgentKeys.push(identity.key);
	}
	const kind = ownOpen > 0 ? 'running' : runningAgentKeys.length > 0 ? 'agents' : 'idle';
	return {
		ownOpen,
		runningAgentKeys,
		kind,
		label: runStateLabel(ownOpen, runningAgentKeys.length)
	};
}
