<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect, waitFor } from 'storybook/test';
	import ProjectLocationsPanel from './ProjectLocationsPanel.svelte';
	import type { ProjectState } from '$lib/api/state';
	import { PROJECT_STATE } from '$lib/test-support/stateFixtures';
	import { stubFetchJson } from '$lib/test-support/storyFetchStubs';

	const { Story } = defineMeta({
		title: 'Projects/ProjectLocationsPanel',
		component: ProjectLocationsPanel,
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
	args={{ selector: PROJECT_STATE.project.project_path }}
	loaders={[
		async () => {
			localStorage.clear();
			stubFetchJson<ProjectState>(PROJECT_STATE);
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await waitFor(() =>
			expect(canvas.getByText('/mnt/data/projects/temet/temet-proxy')).toBeInTheDocument()
		);
		await expect(canvas.getAllByText('main').length).toBeGreaterThan(0);
	}}
>
	{#snippet template(args)}
		<div style="max-width: 1240px; padding: 12px;">
			<ProjectLocationsPanel {...args} />
		</div>
	{/snippet}
</Story>
