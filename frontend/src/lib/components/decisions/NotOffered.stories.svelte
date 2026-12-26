<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { recordFixture } from '$lib/decisions/__fixtures__/records';
	import NotOffered from './NotOffered.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/NotOffered',
		component: NotOffered,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('left out by the time limit of two days')).toBeVisible();
		await expect(canvas.getByText('0.12')).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[600px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<NotOffered items={recordFixture().not_offered} />
			</div>
		</div>
	{/snippet}
</Story>
