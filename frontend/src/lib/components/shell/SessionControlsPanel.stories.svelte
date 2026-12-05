<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect, waitFor, userEvent } from 'storybook/test';
	import SessionControlsPanel from './SessionControlsPanel.svelte';
	import 'augmented-ui/augmented-ui.min.css';
	import type { SessionSteeringRow, SessionEnrolmentRow } from '$lib/api/steering';
	import CollapseStoreProvider from '$lib/components/__harness__/CollapseStoreProvider.svelte';

	const STORY_SESSION = 'sess-controls-11111111-2222-3333-4444-555555555555';
	const STATIC_NOW = new Date('2026-07-02T12:00:00Z').getTime();

	const ENROLMENTS: SessionEnrolmentRow[] = [
		{
			enrolment_id: 501,
			session_id: STORY_SESSION,
			session_uuid: STORY_SESSION,
			steerer_id: 1,
			steerer_name: 'verifier',
			steerer_display_name: 'VerifierSteerer',
			steerer_enabled: true,
			mode: 'augment',
			authority: 'redirect',
			enrolled_at: '2026-07-02T09:00:00Z',
			enrolled_by: 'system',
			disenrolled_at: null
		}
	];

	/** Three steerers enrolled with the same mode and authority, none having fired. */
	const SHARED_ENROLMENTS: SessionEnrolmentRow[] = ['Verifier', 'Monitor over sleep', 'Turn guard'].map(
		(name, i) => ({
			...ENROLMENTS[0]!,
			enrolment_id: 600 + i,
			steerer_id: 10 + i,
			steerer_name: name.toLowerCase().replaceAll(' ', '-'),
			steerer_display_name: name,
			mode: 'drive',
			authority: 'command'
		})
	);

	const ENROLLABLE = [
		{ id: 21, display_name: 'Refocus', enabled: true },
		{ id: 22, display_name: 'Memory keeper', enabled: true }
	];

	function stubSteeringFetch(enrolments: SessionEnrolmentRow[] = ENROLMENTS): () => void {
		const orig = globalThis.fetch;
		globalThis.fetch = (async (input: RequestInfo | URL) => {
			const url = typeof input === 'string' ? input : input.toString();
			if (url.includes('/api/steerers')) {
				return new Response(JSON.stringify(ENROLLABLE), {
					status: 200,
					headers: { 'content-type': 'application/json' }
				});
			}
			if (url.includes('/enrolments')) {
				return new Response(JSON.stringify(enrolments), {
					status: 200,
					headers: { 'content-type': 'application/json' }
				});
			}
			if (url.includes('/steering')) {
				return new Response(JSON.stringify([] as SessionSteeringRow[]), {
					status: 200,
					headers: { 'content-type': 'application/json' }
				});
			}
			return new Response('Not Found', { status: 404, statusText: 'Not Found' });
		}) as typeof fetch;
		return () => {
			globalThis.fetch = orig;
		};
	}

	const { Story } = defineMeta({
		title: 'Shell/SessionControlsPanel',
		component: SessionControlsPanel,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			localStorage.clear();
			const restore = stubSteeringFetch();
			return { restore };
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);

		await expect(canvas.getByText('Session controls')).toBeInTheDocument();
		await waitFor(() => expect(canvas.getByText(/1 steerer/)).toBeInTheDocument());

		const panelToggle = canvas.getByRole('button', { name: /^session controls/i });
		await expect(panelToggle).toHaveAttribute('aria-expanded', 'false');
		await expect(canvas.queryByText('Steerers')).not.toBeInTheDocument();
		await userEvent.click(panelToggle);
		await expect(panelToggle).toHaveAttribute('aria-expanded', 'true');

		await waitFor(() => expect(canvas.getByText('Steerers')).toBeInTheDocument());
		await waitFor(() =>
			expect(
				canvas.getByRole('button', { name: /disenrol from verifiersteerer/i })
			).toBeInTheDocument()
		);
		await expect(canvas.getByText('0 fired')).toBeInTheDocument();
		await expect(canvas.getByText('augment · redirect')).toBeInTheDocument();
		await expect(canvas.queryByText(/enrolled/i)).not.toBeInTheDocument();
		await expect(canvas.queryByText('unknown')).not.toBeInTheDocument();

		await userEvent.click(panelToggle);
		await expect(panelToggle).toHaveAttribute('aria-expanded', 'false');
		await waitFor(() => expect(canvas.queryByText('Steerers')).not.toBeInTheDocument());
		await userEvent.click(panelToggle);
		await expect(panelToggle).toHaveAttribute('aria-expanded', 'true');
		await expect(canvas.getByText('Steerers')).toBeInTheDocument();
	}}
>
	{#snippet template()}
		<CollapseStoreProvider>
			<div style="max-width: 760px; background: var(--surface-bg); padding: 16px;">
				<SessionControlsPanel
					sessionId={STORY_SESSION}
					now={STATIC_NOW}
					verifierEnabled={false}
				/>
			</div>
		</CollapseStoreProvider>
	{/snippet}
</Story>

<Story
	name="SharedValuesOnce"
	loaders={[
		async () => {
			localStorage.clear();
			const restore = stubSteeringFetch(SHARED_ENROLMENTS);
			return { restore };
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() => expect(canvas.getByText(/3 steerers/)).toBeInTheDocument());
		await userEvent.click(canvas.getByRole('button', { name: /^session controls/i }));

		await waitFor(() =>
			expect(canvas.getByText('drive · command · none fired')).toBeInTheDocument()
		);
		await expect(canvas.queryAllByText('0 fired')).toHaveLength(0);
		await expect(canvas.queryAllByText('drive · command')).toHaveLength(0);

		await userEvent.click(canvas.getByRole('button', { name: /enrol session in a steerer/i }));
		const steerer = await canvas.findByRole('combobox', { name: 'Steerer' });
		const authority = canvas.getByRole('combobox', { name: 'Authority' });
		const mode = canvas.getByRole('combobox', { name: 'Mode' });
		await expect(steerer.closest('[data-slot="select"]')).not.toBeNull();
		const tops = [steerer, authority, mode].map((el) => Math.round(el.getBoundingClientRect().top));
		await expect(new Set(tops).size).toBe(1);
	}}
>
	{#snippet template()}
		<CollapseStoreProvider>
			<div style="max-width: 1100px; background: var(--surface-bg); padding: 16px;">
				<SessionControlsPanel
					sessionId={STORY_SESSION}
					now={STATIC_NOW}
					verifierEnabled={false}
				/>
			</div>
		</CollapseStoreProvider>
	{/snippet}
</Story>
