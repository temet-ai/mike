import type { ProxyEvent, SessionSummary } from '$lib/types';
import { deriveSessionStatus, isStreamingLive, type SessionStatus } from '$lib/status';
import { parseIso } from '$lib/time';
import { RECENT_ACTIVE_WINDOW_MS, LIVE_STREAMING_STALE_MS } from '$lib/stores/sessions.svelte';

export function sessionLastSeenMs(s: SessionSummary): number | null {
	const d = parseIso(s.last_seen);
	return d ? d.getTime() : null;
}

export type SessionLifecycle = 'active' | 'open' | 'idle' | 'ended';

/** The words a session's end reason is shown as. */
const END_REASON_WORDS: Record<string, string> = {
	released: 'closed',
	reaped_dead_pid: 'process gone',
	lease_lapsed: 'lease lapsed',
	lapsed: 'lapsed',
	killed: 'killed',
	launch_closed: 'launch closed',
	budget_released: 'budget released',
	runtime_ended: 'runtime ended'
};

/**
 * The session's lifecycle as the server states it (active, open, idle or ended). It is read from
 * the session list and head, never worked out from the last request's status.
 */
export function sessionLifecycle(
	s: Pick<SessionSummary, 'lifecycle'> | null | undefined
): SessionLifecycle | null {
	const lifecycle = s?.lifecycle;
	return lifecycle === 'active' ||
		lifecycle === 'open' ||
		lifecycle === 'idle' ||
		lifecycle === 'ended'
		? lifecycle
		: null;
}

/** The lifecycle as a short label; an ended session carries its reason ("ended (lapsed)"). */
export function sessionLifecycleLabel(
	s: Pick<SessionSummary, 'lifecycle' | 'ended_reason'> | null | undefined
): string | null {
	const lifecycle = sessionLifecycle(s);
	if (lifecycle === null) return null;
	if (lifecycle !== 'ended') return lifecycle;
	const reason = s?.ended_reason;
	if (!reason) return 'ended';
	return `ended (${END_REASON_WORDS[reason] ?? reason.replaceAll('_', ' ')})`;
}

export interface SessionActivity {
	status: SessionStatus;
	isLive: boolean;
	isActive: boolean;
	lifecycle: SessionLifecycle | null;
}

export function deriveSessionActivity(
	s: SessionSummary,
	wsEvent: ProxyEvent | null,
	now: number
): SessionActivity {
	const status = deriveSessionStatus(s.last_status, wsEvent);
	const seenMs = sessionLastSeenMs(s);
	const isLive = isStreamingLive(status, wsEvent, seenMs, now, LIVE_STREAMING_STALE_MS);
	const lifecycle = sessionLifecycle(s);
	const recentlySeen = seenMs !== null && now - seenMs < RECENT_ACTIVE_WINDOW_MS;
	const isActive = isLive || (lifecycle !== null ? lifecycle === 'active' : recentlySeen);
	return { status, isLive, isActive, lifecycle };
}
