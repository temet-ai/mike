import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { __resetApiCacheForTests } from '$lib/stores/cache/apiCache.svelte';
import type { ConsolidationRun } from '$lib/api/memoryDecisions';
import { load, type MemoryPageData } from './+page';

function run(id: number, kind: ConsolidationRun['kind'], startedAt: string): ConsolidationRun {
	return {
		id,
		uuid: `018f7000-0000-7000-8000-${String(id).padStart(12, '0')}`,
		kind,
		trigger: 'schedule',
		status: 'completed',
		started_at: startedAt,
		finished_at: null,
		error: null,
		action_count: 0
	};
}

const UPKEEP = run(1, 'upkeep', '2026-12-17T02:00:00Z');
const GC = run(2, 'gc', '2026-12-17T02:05:00Z');
// Forty session runs on the same day, every one newer than the upkeep and expiry runs.
const SESSIONS = Array.from({ length: 40 }, (_, i) =>
	run(100 + i, 'session', new Date(Date.UTC(2026, 11, 17, 8, i)).toISOString())
);
const STORED: ConsolidationRun[] = [UPKEEP, GC, ...SESSIONS];

function json(body: unknown, status = 200): Response {
	return new Response(JSON.stringify(body), {
		status,
		headers: { 'content-type': 'application/json' }
	});
}

/** Answers the runs route as the server does: filtered by kind, newest first, paged by offset and limit. */
function runsServer(input: RequestInfo | URL): Response {
	const url = new URL(String(input), 'http://localhost');
	if (url.pathname !== '/api/memory/consolidation/runs') return json({}, 404);
	const kind = url.searchParams.get('kind');
	const offset = Number(url.searchParams.get('offset') ?? '0');
	const limit = Number(url.searchParams.get('limit') ?? '50');
	const matching = STORED.filter((r) => kind === null || r.kind === kind).sort((a, b) =>
		b.started_at.localeCompare(a.started_at)
	);
	return json({
		items: matching.slice(offset, offset + limit),
		total_count: matching.length,
		limit,
		offset,
		next_nightly_at: '2026-12-18T03:00:00+02:00'
	});
}

describe('memory page load', () => {
	beforeEach(() => {
		__resetApiCacheForTests();
		vi.stubGlobal(
			'fetch',
			vi.fn(async (input: RequestInfo | URL) => runsServer(input))
		);
	});

	afterEach(() => {
		vi.unstubAllGlobals();
	});

	it('keeps the newest upkeep and expiry runs when more than 30 session runs are newer', async () => {
		const data = (await load({} as Parameters<typeof load>[0])) as MemoryPageData;

		expect(data.runsLoadError).toBeNull();
		const runs = data.runs ?? [];
		expect(runs.find((r) => r.kind === 'upkeep')?.id).toBe(UPKEEP.id);
		expect(runs.find((r) => r.kind === 'gc')?.id).toBe(GC.id);
		expect(runs.find((r) => r.kind === 'session')?.id).toBe(SESSIONS[SESSIONS.length - 1]!.id);
		expect(data.nextNightlyAt).toBe('2026-12-18T03:00:00+02:00');
	});
});
