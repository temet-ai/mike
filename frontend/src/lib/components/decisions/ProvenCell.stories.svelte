<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';

	import ProvenCell from './ProvenCell.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ProvenCell',
		component: ProvenCell,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByTitle('124 of 142 proven right')).toBeVisible();
		await expect(canvas.getByText('0 cases')).toBeVisible();
		await expect(canvas.getByText('No proven cases yet')).toBeInTheDocument();
		await expect(canvas.getByText('—')).toBeVisible();
		await expect(canvasElement.textContent).not.toMatch(/(^|[^\d])0%/);
	}}
>
	{#snippet template()}
		<div class="w-[128px] bg-[var(--surface-bg)] p-4">
			<ProvenCell share={{ right: 124, total: 142 }} />
			<ProvenCell share={{ right: 3, total: 4 }} />
			<ProvenCell share={{ right: 0, total: 0 }} />
			<ProvenCell />
		</div>
	{/snippet}
</Story>
