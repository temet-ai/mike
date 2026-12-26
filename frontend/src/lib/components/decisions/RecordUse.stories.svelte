<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { recordFixture } from '$lib/decisions/__fixtures__/records';
	import RecordUse from './RecordUse.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RecordUse',
		component: RecordUse,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('The reply names the port')).toBeVisible();
		await expect(canvas.getByText(/^Arrived at the thread of m2/)).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[600px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<RecordUse record={recordFixture()} />
			</div>
		</div>
	{/snippet}
</Story>
