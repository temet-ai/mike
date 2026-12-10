<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { userEvent, within, expect, waitFor } from 'storybook/test';
	import SessionStatePanel from './SessionStatePanel.svelte';
	import type { SessionState } from '$lib/api/state';
	import { SESSION_STATE, STATE_SESSION_ID } from '$lib/test-support/stateFixtures';
	import { stubFetchJson } from '$lib/test-support/storyFetchStubs';

	const { Story } = defineMeta({
		title: 'Memory/SessionStatePanel',
		component: SessionStatePanel,
		tags: ['autodocs']
	});
</script>

<script lang="ts">
	import { setContext } from 'svelte';
	import { COLLAPSE_STORE_KEY } from '$lib/context-keys';
	import { createCollapseStore } from '$lib/stores/collapseState.svelte';

	setContext(COLLAPSE_STORE_KEY, createCollapseStore());
</script>

<Story
	name="Populated"
	args={{ sessionId: STATE_SESSION_ID }}
	loaders={[
		async () => {
			localStorage.clear();
			stubFetchJson<SessionState>(SESSION_STATE);
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await userEvent.click(canvas.getByRole('button', { name: /^what the session holds now/i }));
		await waitFor(() => expect(canvas.getByRole('table')).toBeInTheDocument());
		await expect(canvas.getByText('#3902')).toBeInTheDocument();
		await expect(canvas.getByText('48 of 50')).toBeInTheDocument();
		await expect(canvas.getByText('missed')).toBeInTheDocument();
	}}
>
	{#snippet template(args)}
		<div style="max-width: 1100px; padding: 12px;">
			<SessionStatePanel {...args} />
		</div>
	{/snippet}
</Story>
