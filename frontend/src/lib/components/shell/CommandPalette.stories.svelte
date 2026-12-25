<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { userEvent, within, expect, waitFor } from 'storybook/test';
	import { __setRetryDelaysForTesting, __resetRetryDelaysForTesting } from '$lib/api';
	import type { FeatureDto } from '$lib/api/settings';
	import type { FleetProjectWithCounts } from '$lib/fleet/types';
	import { shellState } from '$lib/stores/shellState.svelte';
	import { stubFetchJsonRouter, typed } from '$lib/test-support/storyFetchStubs';
	import type { SessionSummary } from '$lib/types';
	import CommandPaletteHarness from '../__harness__/CommandPaletteHarness.svelte';

	function session(
		id: string,
		title: string,
		folder: string,
		requests: number,
		prompt: string
	): SessionSummary {
		return {
			id,
			project: folder,
			project_id: 1,
			project_resolution: 'git',
			cwd: folder,
			first_seen: '2026-06-26T17:18:00Z',
			last_seen: '2026-06-27T19:11:00Z',
			request_count: requests,
			models: ['claude-opus-4-8'],
			last_status: 'Complete',
			title,
			originating_operator_prompt: prompt,
			pinned: false
		};
	}

	const SESSIONS: SessionSummary[] = [
		session(
			'f1c8a2d0-7b4e-4a90-b3c2-9d5e8a1f6c20',
			'Reorganize settings nav and routes',
			'/Users/vimes/projects/temet/temet-proxy',
			279,
			'Move the workers to a settings page of their own.'
		),
		session(
			'3b7e9c14-52aa-4f0d-8c61-0e4d7a92b5f3',
			'Search finds a session by its first prompt',
			'/Users/vimes/projects/temet/temet-proxy',
			64,
			'Reorganize the search box so a session is found by what was asked.'
		),
		session(
			'a90d41e6-1f38-4c75-9b2e-6c5f30d8e7a1',
			'Publish the kit gallery',
			'/Users/vimes/projects/temet/ask-kit',
			112,
			'Put every kit on one page with its install line.'
		)
	];

	/** The sessions route as the server answers it: `search` matches a title or the session's own text. */
	function sessionsFor(url: string): SessionSummary[] {
		const search = new URL(url, 'http://localhost').searchParams.get('search')?.toLowerCase();
		if (!search) return SESSIONS;
		return SESSIONS.filter((s) =>
			`${s.title} ${s.originating_operator_prompt}`.toLowerCase().includes(search)
		);
	}

	const { Story } = defineMeta({
		title: 'Shell/CommandPalette',
		component: CommandPaletteHarness,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			localStorage.clear();
			stubFetchJsonRouter((_method, url) => {
				if (url.includes('/api/sessions')) return typed<SessionSummary[]>(sessionsFor(url));
				if (url.includes('/api/projects')) return typed<FleetProjectWithCounts[]>([]);
				return typed<FeatureDto[]>([]);
			});
			return {};
		}
	]}
	parameters={{
		sveltekit_experimental: {
			state: {
				page: {
					url: new URL('http://localhost/sessions/example'),
					params: { sessionId: 'example' },
					route: { id: '/sessions/[sessionId]' }
				}
			}
		}
	}}
	play={async () => {
		const body = within(document.body);
		const input = await body.findByRole('combobox', {
			name: 'Search pages, sessions and commands'
		});
		await waitFor(() => expect(input).toHaveFocus());
		const options = body.getAllByRole('option');
		const secondOption = options[1];
		if (!secondOption) throw new Error('Expected at least two command options');
		await expect(options[0]).toHaveAttribute('aria-selected', 'true');
		await userEvent.keyboard('{ArrowDown}');
		await expect(options[1]).toHaveAttribute('aria-selected', 'true');
		await expect(input).toHaveAttribute('aria-activedescendant', secondOption.id);

		const originalFetch = globalThis.fetch;
		__setRetryDelaysForTesting([0, 0, 0]);
		globalThis.fetch = async (request, init) => {
			const url = request instanceof Request ? request.url : String(request);
			if (url.includes('/api/sessions')) {
				return new Response(JSON.stringify({ error: 'session store unavailable' }), {
					status: 503,
					headers: { 'content-type': 'application/json' }
				});
			}
			return originalFetch(request, init);
		};
		try {
			await userEvent.type(input, 'unmatched-session');
			await expect(await body.findByRole('alert', {}, { timeout: 3000 })).toHaveTextContent(
				'Sessions search failed'
			);
			await userEvent.keyboard('{Home}');
			await expect((input as HTMLInputElement).selectionStart).toBe(0);
			await userEvent.clear(input);
			await waitFor(() => expect(body.queryByRole('alert')).not.toBeInTheDocument());
			await waitFor(() =>
				expect(body.getByRole('option', { name: /Pin current session/ })).not.toHaveAttribute(
					'aria-disabled',
					'true'
				)
			);
		} finally {
			globalThis.fetch = originalFetch;
			__resetRetryDelaysForTesting();
		}

		await userEvent.click(body.getByRole('button', { name: 'Close command palette' }));
		await waitFor(() => expect(body.queryByRole('dialog')).not.toBeInTheDocument());
		shellState.commandPaletteOpen = true;
		const reopenedInput = await body.findByRole('combobox');
		await userEvent.hover(body.getByRole('option', { name: /Open Help drawer/ }));
		reopenedInput.focus();
		await userEvent.keyboard('{Tab}');
		await expect(body.getByRole('button', { name: 'Close command palette' })).toHaveFocus();
		await userEvent.keyboard('{Enter}');
		await waitFor(() => expect(body.queryByRole('dialog')).not.toBeInTheDocument());
		await expect(shellState.helpDrawerOpen).toBe(false);
		shellState.commandPaletteOpen = true;
		await body.findByRole('combobox');
		await userEvent.keyboard('{Escape}');
		await waitFor(() => expect(body.queryByRole('dialog')).not.toBeInTheDocument());

		shellState.commandPaletteOpen = true;
		await userEvent.type(await body.findByRole('combobox'), 'reorganize');
		const found = await body.findByRole('group', { name: 'Sessions · 2' });
		await expect(
			within(found).getByRole('option', { name: /Reorganize settings nav and routes/ })
		).toBeVisible();
		await expect(
			within(found).getByRole('option', { name: /“reorganize” in the first prompt/ })
		).toBeVisible();
		await expect(body.queryByRole('alert')).not.toBeInTheDocument();
		await expect(body.getByRole('dialog')).not.toHaveTextContent(/search failed/i);
	}}
/>
