import { onApiCacheUpdate } from '$lib/stores/cache/apiCache.svelte';

/**
 * Calls `again` when a newer answer of the decisions API arrives, and when the reader comes back to
 * the page, which is what makes the cache ask for one. Returns the way to stop.
 */
export function onDecisionsRefresh(again: () => void): () => void {
	const stop = onApiCacheUpdate('/api/decisions', again, { prefix: true });
	const seen = () => {
		if (document.visibilityState === 'visible') again();
	};
	document.addEventListener('visibilitychange', seen);
	return () => {
		stop();
		document.removeEventListener('visibilitychange', seen);
	};
}
