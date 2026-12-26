import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import { __resetApiCacheForTests } from '$lib/stores/cache/apiCache.svelte';
import { load as loadAssistants, type AssistantsPageData } from './assistants/+page';
import { load as loadIntegrations, type IntegrationsPageData } from './integrations/+page';

let answerModels: (models: { model: string }[]) => void;

beforeEach(() => {
	vi.useFakeTimers();
	__resetApiCacheForTests();
	const models = new Promise<Response>((resolve) => {
		answerModels = (rows) => resolve(Response.json({ days: 30, models: rows }));
	});
	vi.stubGlobal('fetch', (path: string) =>
		path.startsWith('/api/usage/models')
			? models
			: Promise.resolve(Response.json({ settings: [], features: [], steerers: [] }))
	);
});
afterEach(() => {
	vi.useRealTimers();
	vi.unstubAllGlobals();
});

const pages: [string, () => Promise<AssistantsPageData | IntegrationsPageData>][] = [
	['assistants', () => loadAssistants({} as Parameters<typeof loadAssistants>[0])],
	['integrations', () => loadIntegrations({} as Parameters<typeof loadIntegrations>[0])]
];

it.each(pages)('the %s page does not wait for a slow model usage query', async (_name, load) => {
	const loaded = load();
	await vi.advanceTimersByTimeAsync(1100);
	expect(await loaded).toMatchObject({ modelUsageLate: true });
});

it.each(pages)('the %s page has the models that answer in time', async (_name, load) => {
	const loaded = load();
	await vi.advanceTimersByTimeAsync(300);
	answerModels([{ model: 'claude-opus-5-6' }]);
	await vi.advanceTimersByTimeAsync(100);
	const data = await loaded;
	expect(data.modelUsageLate).toBe(false);
	expect(JSON.stringify(data)).toContain('claude-opus-5-6');
});
