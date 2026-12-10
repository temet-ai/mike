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
		await expect(canvas.getByText('not checked yet')).toBeInTheDocument();
		await expect(canvas.getByRole('link', { name: '51479fa5a' })).toBeInTheDocument();
	}}
>
	{#snippet template()}
		<div class="h-[900px] w-full max-w-[1240px] overflow-y-auto bg-[var(--surface-bg)]">
			<Page />
		</div>
	{/snippet}
</Story>
