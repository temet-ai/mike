<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { userEvent, within, expect, waitFor } from 'storybook/test';
	import Page from './+page.svelte';
	import { MACHINES } from '$lib/test-support/stateFixtures';
	import type { MachineNow } from '$lib/api/state';
	import { stubFetchJson } from '$lib/test-support/storyFetchStubs';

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
			stubFetchJson<MachineNow[]>(MACHINES);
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
	}}
>
	{#snippet template()}
		<div class="h-[900px] w-full max-w-[1240px] overflow-y-auto bg-[var(--surface-bg)]">
			<Page />
		</div>
	{/snippet}
</Story>
