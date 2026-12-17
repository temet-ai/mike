import { ApiError } from '$lib/api';
import { cachedGet } from '$lib/stores/cache/apiCache.svelte';

export type CapabilityState = 'active' | 'degraded' | 'inert' | 'off';

export type ActorProblem =
	'ready_not_taken' | 'held_too_long' | 'keeps_failing' | 'repeats_calls' | 'stores_nothing';

/** The standing of one actor's work now and its last 24 hours; a null count is not known. */
export interface ActorWork {
	actor: string;
	/** The eight counts are null for an actor whose work is not queued per piece. */
	ready: number | null;
	running: number | null;
	refused: number | null;
	waiting: number | null;
	scheduled: number | null;
	left_out: number | null;
	off: number | null;
	failed: number | null;
	oldest_ready_secs: number | null;
	/** Age of the oldest refused or waiting piece. */
	oldest_held_secs: number | null;
	most_attempts: number | null;
	completed: number | null;
	useful: number | null;
	last_useful_at: string | null;
	p50_secs: number | null;
	p95_secs: number | null;
	p99_secs: number | null;
	calls: number;
	refused_calls: number;
	repeated_calls: number;
	cost_usd: number | null;
	calls_without_price: number;
	cost_per_useful_usd: number | null;
	detail: Record<string, unknown> | null;
	problems: ActorProblem[];
}

export interface CapabilityRow {
	id: string;
	label: string;
	state: CapabilityState;
	detail: string;
	fix: string;
	/** Only on the `scoped_work` row, and absent there while the figures are not known. */
	work?: ActorWork[];
}

export interface CapabilitiesResponse {
	capabilities: CapabilityRow[];
}

export async function getCapabilities(): Promise<CapabilityRow[]> {
	const path = '/api/capabilities';
	return cachedGet(path, async () => {
		const res = await fetch(path, { headers: { accept: 'application/json' } });
		if (!res.ok) {
			throw new ApiError(`GET ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
		}
		const data = (await res.json()) as CapabilitiesResponse;
		return data.capabilities ?? [];
	});
}

interface DbCostReport {
	report?: { offenders?: { queryid: string; query: string }[] };
}

/** The SQL of one over-budget statement, from `/api/db-cost`; `null` when the report no longer lists it. */
export async function getDbCostStatement(queryId: string): Promise<string | null> {
	const path = '/api/db-cost';
	const res = await fetch(path, { headers: { accept: 'application/json' } });
	if (!res.ok) {
		throw new ApiError(`GET ${path} failed: ${res.status} ${res.statusText}`, res.status, path);
	}
	const data = (await res.json()) as DbCostReport;
	return data.report?.offenders?.find((o) => o.queryid === queryId)?.query ?? null;
}
