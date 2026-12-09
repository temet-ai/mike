import { getRequest } from '$lib/api';
import type { RequestDetail } from '$lib/types';

const detailCache = new Map<number, RequestDetail>();
const CONCURRENCY = 6;

/** A request's detail; kept once the request has completed, refetched while it is still open. */
export async function requestDetailCached(id: number): Promise<RequestDetail> {
	const cached = detailCache.get(id);
	if (cached) return cached;
	const detail = await getRequest(id);
	if (detail.completed_at !== null) detailCache.set(id, detail);
	return detail;
}

export async function fetchRequestDetails(
	ids: readonly number[],
	isStale: () => boolean
): Promise<RequestDetail[]> {
	const results: RequestDetail[] = [];
	const queue = [...ids];
	async function worker(): Promise<void> {
		for (;;) {
			if (isStale()) return;
			const id = queue.shift();
			if (id === undefined) return;
			const detail = await requestDetailCached(id);
			if (isStale()) return;
			results.push(detail);
		}
	}
	const workerCount = Math.min(CONCURRENCY, ids.length);
	await Promise.all(Array.from({ length: workerCount }, worker));
	return results;
}

export function clearRequestDetailCache(): void {
	detailCache.clear();
}
