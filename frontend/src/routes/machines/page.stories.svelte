<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { userEvent, within, expect, waitFor } from 'storybook/test';
	import Page from './+page.svelte';
	import { FAILING, MACHINES, MIKE_STATE_OK } from '$lib/test-support/stateFixtures';
	import type { MachineNow, MikeState } from '$lib/api/state';
	import { stubFetchJsonRouter, typed } from '$lib/test-support/storyFetchStubs';

	const { Story } = defineMeta({
		title: 'Routes/Machines',
		component: Page,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	loaders={[
		async () => {
			stubFetchJsonRouter((_method, url) =>
				url.includes('/api/mike/state')
					? typed<MikeState>({ ...MIKE_STATE_OK, failing: FAILING })
					: typed<MachineNow[]>(MACHINES)
			);
			return {};
		}
	]}
	parameters={{
		layout: 'fullscreen',
		sveltekit_experimental: {
			state: { page: { url: new URL('http://localhost/machines'), params: {} } }
		}
	}}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const mac = await canvas.findByRole('button', { name: /^mac$/ });
		await userEvent.click(mac);
		await waitFor(() => expect(canvas.getByText('agy CLI')).toBeInTheDocument());
		await expect(canvas.getByText('Claude account')).toBeInTheDocument();
		await expect(canvas.getByText('not checked yet')).toBeInTheDocument();
		await expect(canvas.getByRole('link', { name: 'newer build' })).toHaveAttribute(
			'href',
			'https://github.com/temet-ai/mike/commit/51479fa5a0c1d2e3f4a5b6c7d8e9f0a1b2c3d4e5'
		);
		const failing = await canvas.findByRole('table', { name: 'Keeps failing' });
		await expect(within(failing).getByText('learning_promote')).toBeInTheDocument();
	}}
>
	{#snippet template()}
		<div class="h-[900px] w-full max-w-[1240px] overflow-y-auto bg-[var(--surface-bg)]">
			<Page />
		</div>
	{/snippet}
</Story>
