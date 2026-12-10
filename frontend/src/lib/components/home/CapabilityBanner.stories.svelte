<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { userEvent, within, expect, waitFor } from 'storybook/test';
	import CapabilityBanner from './CapabilityBanner.svelte';
	import type { MikeState } from '$lib/api/state';
	import { MIKE_STATE_DEGRADED } from '$lib/test-support/stateFixtures';
	import { stubFetchJson } from '$lib/test-support/storyFetchStubs';

	const { Story } = defineMeta({
		title: 'Home/CapabilityBanner',
		component: CapabilityBanner,
		tags: ['autodocs']
	});
</script>

<Story
	name="Degraded"
	loaders={[
		async () => {
			localStorage.clear();
			stubFetchJson<MikeState>(MIKE_STATE_DEGRADED);
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() => expect(canvas.getAllByRole('status')).toHaveLength(2));
		await expect(canvas.getByRole('link', { name: 'Open integrations' })).toBeInTheDocument();
		await expect(canvas.getByRole('link', { name: 'Open embedding settings' })).toBeInTheDocument();
		await expect(canvas.queryByText(/restart pending/i)).not.toBeInTheDocument();
		await userEvent.click(canvas.getByRole('button', { name: /dismiss llm credit/i }));
		await waitFor(() => expect(canvas.getAllByRole('status')).toHaveLength(1));
	}}
>
	{#snippet template()}
		<div style="max-width: 1100px; padding: 12px;">
			<CapabilityBanner />
		</div>
	{/snippet}
</Story>
