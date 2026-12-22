// @vitest-environment jsdom

import { describe, expect, it, beforeEach, afterEach, vi } from 'vitest';
import { render, cleanup } from '@testing-library/svelte';
import { tick } from 'svelte';
import { buildSessionSummary } from '$lib/components/__fixtures__/session';

const apiMock = vi.hoisted(() => ({
	listSessions: vi.fn(),
	patchSessionPin: vi.fn()
}));

const settingsApiMock = vi.hoisted(() => ({
	getFeatures: vi.fn()
}));

const pageMock = vi.hoisted(() => ({
	page: {
		url: { pathname: '/', searchParams: new URLSearchParams() },
		params: {} as Record<string, string | undefined>,
		route: { id: '/' },
		status: 200,
		error: null,
		data: {},
		form: null,
		state: {}
	}
}));

const browserMock = vi.hoisted(() => ({ browser: true }));

vi.mock('$lib/api', async () => {
	const { ApiError } = await import('$lib/test-support/apiError');
	return { ...apiMock, ApiError };
});
vi.mock('$lib/api/settings', () => settingsApiMock);
vi.mock('$lib/stores/shellState.svelte', async () =>
	(await import('$lib/test-support/shellState-mock')).makeShellMock({ commandPaletteOpen: true })
);
vi.mock('$app/navigation', async () => ({
	goto: (await import('$lib/test-support/app-navigation-mock')).makeGotoMock()
}));
vi.mock('$app/state', () => pageMock);
vi.mock('$app/env', () => browserMock);

import CommandPalette from './CommandPalette.svelte';
import { shellState } from '$lib/stores/shellState.svelte';
import { goto } from '$app/navigation';

const gotoMock = vi.mocked(goto);

beforeEach(() => {
	vi.useFakeTimers();
	apiMock.listSessions.mockReset();
	apiMock.listSessions.mockResolvedValue([]);
	settingsApiMock.getFeatures.mockReset();
	settingsApiMock.getFeatures.mockResolvedValue([
		{ key: 'recall_injector', enabled: true, scope: 'session', applies: 'new_sessions' },
		{ key: 'client_serves_recall', enabled: true, scope: 'global', applies: 'immediate' }
	]);
	gotoMock.mockClear();
	shellState.commandPaletteOpen = true;
	if (typeof window !== 'undefined') {
		try {
			window.localStorage.clear();
		} catch {
			// Storage is unavailable (private mode or full); the value is simply not kept.
		}
	}
});

afterEach(() => {
	cleanup();
	vi.useRealTimers();
});

function findInput(): HTMLInputElement | null {
	return document.querySelector<HTMLInputElement>('input[role="combobox"]');
}

function typeQuery(input: HTMLInputElement, value: string): void {
	input.value = value;
	input.dispatchEvent(new Event('input', { bubbles: true }));
}

async function renderPalette(): Promise<HTMLInputElement> {
	render(CommandPalette, { props: {} });
	await tick();
	const input = findInput();
	expect(input).not.toBeNull();
	return input as HTMLInputElement;
}

/** The calls that carry a search query; the name scan lists sessions page by page without one. */
function searchCalls(): unknown[][] {
	return apiMock.listSessions.mock.calls.filter(
		(call) => (call[0] as { search?: string } | undefined)?.search !== undefined
	);
}

describe('CommandPalette — session search (Phase A4)', () => {
	it('does not search for one-character or whitespace-only queries', async () => {
		const input = await renderPalette();
		for (const query of ['a', '     ']) {
			typeQuery(input, query);
			await vi.advanceTimersByTimeAsync(500);
		}
		expect(searchCalls()).toHaveLength(0);
	});

	it('calls listSessions with the trimmed query and bounded limit after 200ms', async () => {
		apiMock.listSessions.mockResolvedValue([buildSessionSummary({ id: 'sess-trgm-1' })]);

		const input = await renderPalette();
		typeQuery(input, '  pro  ');
		await vi.advanceTimersByTimeAsync(100);
		expect(searchCalls()).toHaveLength(0);

		await vi.advanceTimersByTimeAsync(200);
		expect(searchCalls()).toHaveLength(1);
		expect(apiMock.listSessions).toHaveBeenCalledWith({
			search: 'pro',
			limit: 50
		});
	});

	it('coalesces rapid typing into a single trailing-edge fetch', async () => {
		apiMock.listSessions.mockResolvedValue([]);

		const input = await renderPalette();
		typeQuery(input, 'p');
		await vi.advanceTimersByTimeAsync(50);
		typeQuery(input, 'pr');
		await vi.advanceTimersByTimeAsync(50);
		typeQuery(input, 'pro');
		await vi.advanceTimersByTimeAsync(50);
		typeQuery(input, 'proj');
		expect(searchCalls()).toHaveLength(0);

		await vi.advanceTimersByTimeAsync(250);
		expect(searchCalls()).toHaveLength(1);
		expect(apiMock.listSessions).toHaveBeenCalledWith({
			search: 'proj',
			limit: 50
		});
		await vi.advanceTimersByTimeAsync(2_000);
		expect(searchCalls()).toHaveLength(1);
	});

	it('drops below-gate queries WITHOUT firing listSessions, even after a prior >=2 hit', async () => {
		apiMock.listSessions.mockResolvedValue([buildSessionSummary()]);

		const input = await renderPalette();

		typeQuery(input, 'pr');
		await vi.advanceTimersByTimeAsync(250);
		expect(searchCalls()).toHaveLength(1);

		typeQuery(input, 'p');
		await vi.advanceTimersByTimeAsync(500);
		expect(searchCalls()).toHaveLength(1);

		typeQuery(input, '');
		await vi.advanceTimersByTimeAsync(500);
		expect(searchCalls()).toHaveLength(1);
	});
});

describe('CommandPalette — settings', () => {
	function optionTexts(): string[] {
		return [...document.querySelectorAll('[role="option"]')].map((o) => o.textContent ?? '');
	}
	async function pressEnter(input: HTMLInputElement): Promise<void> {
		input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
		await vi.advanceTimersByTimeAsync(10);
	}

	it("lists Settings and each tab for 'settings'", async () => {
		const input = await renderPalette();
		typeQuery(input, 'settings');
		await tick();
		const texts = optionTexts().join('\n');
		for (const tab of [
			'Steering settings',
			'Workers settings',
			'Assistants settings',
			'Embedding settings',
			'Knowledge settings',
			'Flagging settings',
			'Integrations settings',
			'History settings'
		]) {
			expect(texts).toContain(tab);
		}
		expect(texts).toContain('General settings and switches');
	});

	it("opens the settings page with the switch searched for 'Recall from'", async () => {
		const input = await renderPalette();
		typeQuery(input, 'Recall from');
		await tick();
		expect(optionTexts()[0]).toContain('Recall from project memory');
		await pressEnter(input);
		expect(gotoMock).toHaveBeenCalledWith('/settings?find=Recall%20from%20project%20memory');
	});

	it('says where each setting lives, so two with one name are told apart', async () => {
		const input = await renderPalette();
		typeQuery(input, 'recall from project');
		await tick();
		await vi.advanceTimersByTimeAsync(50);
		const rows = optionTexts().filter((t) => t.trim().startsWith('Recall from project memory'));
		expect(rows).toHaveLength(2);
		expect(rows.some((t) => t.includes('General › Session features'))).toBe(true);
		expect(rows.some((t) => t.includes('General › Served by tether'))).toBe(true);
		expect(optionTexts().join(' ')).not.toContain('in its search words');
	});

	it("finds a switch that a part of mike declares by the part's own words", async () => {
		settingsApiMock.getFeatures.mockResolvedValue([
			{
				key: 'sample_toggle',
				enabled: true,
				scope: 'global',
				applies: 'immediate',
				label: 'Sample switch',
				description: 'Turns the zebra on.'
			}
		]);
		const input = await renderPalette();
		await vi.advanceTimersByTimeAsync(10);
		for (const query of ['Sample switch', 'zebra']) {
			typeQuery(input, query);
			await tick();
			expect(optionTexts()[0]).toContain('Sample switch');
			expect(optionTexts()[0]).toContain('General › Global settings');
		}
		await pressEnter(input);
		expect(gotoMock).toHaveBeenCalledWith('/settings?find=Sample%20switch');
	});

	it("opens the settings page with the switch searched for 'Live correction'", async () => {
		const input = await renderPalette();
		typeQuery(input, 'Live correction');
		await tick();
		expect(optionTexts()[0]).toContain('Live correction');
		await pressEnter(input);
		expect(gotoMock).toHaveBeenCalledWith('/settings?find=Live%20correction');
	});
});

describe('CommandPalette — settings tab targets', () => {
	const targets: Array<[string, string]> = [
		['Settings', '/settings'],
		['Steering settings', '/settings/steering'],
		['Workers settings', '/settings/workers'],
		['Assistants settings', '/settings/assistants'],
		['Embedding settings', '/settings/embedding'],
		['Knowledge settings', '/settings/knowledge'],
		['Flagging settings', '/settings/flagging'],
		['Integrations settings', '/settings/integrations'],
		['History settings', '/settings/history']
	];
	for (const [title, href] of targets) {
		it(`'${title}' leads to ${href}`, async () => {
			const input = await renderPalette();
			typeQuery(input, title);
			await tick();
			const first = document.querySelector('[role="option"]') as HTMLElement;
			expect(first.textContent).toContain(title);
			first.click();
			await vi.advanceTimersByTimeAsync(10);
			expect(gotoMock).toHaveBeenCalledWith(href);
		});
	}
});
