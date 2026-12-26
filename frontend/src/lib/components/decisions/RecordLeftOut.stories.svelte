<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { recordFixture } from '$lib/decisions/__fixtures__/records';
	import RecordLeftOut from './RecordLeftOut.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RecordLeftOut',
		component: RecordLeftOut,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('the oldest 4 messages')).toBeVisible();
		await expect(canvas.getByText('not available')).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[600px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<RecordLeftOut record={recordFixture({ missing: ['the earlier replies'] })} />
			</div>
		</div>
	{/snippet}
</Story>
