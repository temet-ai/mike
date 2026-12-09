import { describe, expect, it } from 'vitest';
import { normalizeFlowDataset } from './projection';
import { FLOW_SESSION_ID, flowActivity, flowActor, flowTime } from './__fixtures__/sessionFlow';
import {
	agentModels,
	agentStatusAt,
	agentRequestSpan,
	flowNowMs,
	openRequestIsLive,
	OPEN_REQUEST_STALE_MS,
	type AgentStatusEvidence
} from './agentDetail';

function requestActivity(
	id: string,
	overrides: Parameters<typeof flowActivity>[1] = {}
): ReturnType<typeof flowActivity> {
	return flowActivity(id, {
		actor_id: 'worker:1',
		source: {
			table: 'requests',
			row_id: id,
			session_id: FLOW_SESSION_ID,
			request_id: id,
			detail_href: `/api/requests/${id}`
		},
		...overrides
	});
}

describe('agentRequestSpan', () => {
	it('spans from the earliest start to the latest completion', () => {
		const dataset = normalizeFlowDataset({
			sessionId: FLOW_SESSION_ID,
			actors: [flowActor('worker:1')],
			activities: [
				requestActivity('201', { occurred_at: flowTime(0), ended_at: flowTime(1_000) }),
				requestActivity('202', { occurred_at: flowTime(2_000), ended_at: flowTime(5_000) })
			]
		});
		const span = agentRequestSpan(dataset, ['worker:1']);
		expect(span.startMs).toBe(Date.parse(flowTime(0)));
		expect(span.endMs).toBe(Date.parse(flowTime(5_000)));
		expect(span.open).toBe(false);
	});

	it('reports open when a request has started but not ended', () => {
		const dataset = normalizeFlowDataset({
			sessionId: FLOW_SESSION_ID,
			actors: [flowActor('worker:1')],
			activities: [requestActivity('201', { occurred_at: flowTime(0), ended_at: null })]
		});
		expect(agentRequestSpan(dataset, ['worker:1']).open).toBe(true);
	});

	it('ignores activities for actors outside the given set', () => {
		const dataset = normalizeFlowDataset({
			sessionId: FLOW_SESSION_ID,
			actors: [flowActor('worker:1'), flowActor('worker:2')],
			activities: [
				flowActivity('201', {
					actor_id: 'worker:2',
					source: {
						table: 'requests',
						row_id: '201',
						session_id: FLOW_SESSION_ID,
						request_id: '201',
						detail_href: null
					}
				})
			]
		});
		const span = agentRequestSpan(dataset, ['worker:1']);
		expect(span.startMs).toBeNull();
		expect(span.endMs).toBeNull();
		expect(span.open).toBe(false);
	});
});

describe('agentModels', () => {
	it('collects the distinct models used across an actor set', () => {
		const dataset = normalizeFlowDataset({
			sessionId: FLOW_SESSION_ID,
			actors: [flowActor('worker:1')],
			activities: [
				requestActivity('201', {
					metadata: { ...flowActivity().metadata, model: 'claude-opus-5' }
				}),
				requestActivity('202', {
					metadata: { ...flowActivity().metadata, model: 'claude-opus-5' }
				}),
				requestActivity('203', {
					metadata: { ...flowActivity().metadata, model: 'claude-haiku-5' }
				})
			]
		});
		expect(agentModels(dataset, ['worker:1'])).toEqual(['claude-haiku-5', 'claude-opus-5']);
	});

	it('returns an empty list when no request activity carries a model', () => {
		const dataset = normalizeFlowDataset({
			sessionId: FLOW_SESSION_ID,
			actors: [flowActor('worker:1')],
			activities: [requestActivity('201')]
		});
		expect(agentModels(dataset, ['worker:1'])).toEqual([]);
	});
});

describe('agentStatusAt', () => {
	const T0 = Date.parse(flowTime(0));
	const MIN = 60_000;
	const identity = { pending: false, workerActorIds: ['worker:1'] };
	function datasetOf(...activities: ReturnType<typeof requestActivity>[]) {
		return normalizeFlowDataset({
			sessionId: FLOW_SESSION_ID,
			actors: [flowActor('worker:1')],
			activities
		});
	}
	const evidence = (
		stopReason: string | null,
		endedAtMs: number | null,
		extra: Partial<AgentStatusEvidence> = {}
	): AgentStatusEvidence => ({
		failed: false,
		resultIsFinal: false,
		lastOwn: { requestId: 202, stopReason, endedAtMs },
		...extra
	});
	const twoRequests = datasetOf(
		requestActivity('201', { occurred_at: flowTime(0), ended_at: flowTime(MIN) }),
		requestActivity('202', { occurred_at: flowTime(2 * MIN), ended_at: flowTime(3 * MIN) })
	);

	it('is running while its newest request is open and recent', () => {
		const dataset = datasetOf(requestActivity('201', { occurred_at: flowTime(0), ended_at: null }));
		expect(agentStatusAt(dataset, identity, undefined, T0 + MIN).status).toBe('active');
	});

	it('is running while its own tool works: the last request ended in a tool call minutes ago', () => {
		const view = agentStatusAt(
			twoRequests,
			identity,
			evidence('tool_use', T0 + 3 * MIN),
			T0 + 8 * MIN
		);
		expect(view.status).toBe('active');
		expect(view.startMs).toBe(T0);
	});

	it('has no answer once a tool-call ending is older than the stale window', () => {
		const at = T0 + 3 * MIN + OPEN_REQUEST_STALE_MS + 1;
		expect(
			agentStatusAt(twoRequests, identity, evidence('tool_use', T0 + 3 * MIN), at).status
		).toBe('stalled');
	});

	it('is finished by its own end_turn answer or a foreground result, and reports when it ended', () => {
		const view = agentStatusAt(
			twoRequests,
			identity,
			evidence('end_turn', T0 + 3 * MIN),
			T0 + 9 * MIN
		);
		expect(view.status).toBe('finished');
		expect(view.endMs).toBe(T0 + 3 * MIN);
		const foreground = evidence('tool_use', T0 + 3 * MIN, { resultIsFinal: true });
		expect(agentStatusAt(twoRequests, identity, foreground, T0 + 9 * MIN).status).toBe('finished');
	});

	it('replays the past: an agent that made a later request was still running then', () => {
		const view = agentStatusAt(
			twoRequests,
			identity,
			evidence('end_turn', T0 + 3 * MIN),
			T0 + 90_000
		);
		expect(view.status).toBe('active');
	});

	it('does not hold an agent open on a request the capture never closed when later ones followed', () => {
		const dataset = datasetOf(
			requestActivity('201', { occurred_at: flowTime(0), ended_at: null }),
			requestActivity('202', { occurred_at: flowTime(2 * MIN), ended_at: flowTime(3 * MIN) })
		);
		const view = agentStatusAt(dataset, identity, evidence('end_turn', T0 + 3 * MIN), T0 + 5 * MIN);
		expect(view.status).toBe('finished');
		expect(openRequestIsLive(T0 - OPEN_REQUEST_STALE_MS - 1, T0)).toBe(false);
	});

	it('waits for its evidence, and reports failure and unmatched dispatches', () => {
		expect(agentStatusAt(twoRequests, identity, undefined, T0 + 9 * MIN).status).toBe('checking');
		const failed = evidence('end_turn', T0 + 3 * MIN, { failed: true });
		expect(agentStatusAt(twoRequests, identity, failed, T0 + 9 * MIN).status).toBe('failed');
		expect(
			agentStatusAt(twoRequests, { ...identity, pending: true }, undefined, T0 + 9 * MIN).status
		).toBe('not_matched');
	});
});

describe('flowNowMs', () => {
	const F = 1_000_000_000;
	it('is the moment shown when replaying the past', () => {
		expect(flowNowMs(F - 5_000, F, F + 60_000)).toBe(F - 5_000);
	});
	it('follows the wall clock at the live edge of a flow read recently', () => {
		expect(flowNowMs(F, F, F + 60_000)).toBe(F + 60_000);
	});
	it("keeps the server's clock for a capture read long ago", () => {
		expect(flowNowMs(F, F, F + 40 * 24 * 3_600_000)).toBe(F);
	});
});
