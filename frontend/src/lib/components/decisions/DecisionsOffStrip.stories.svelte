<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';

	import DecisionsOffStrip from './DecisionsOffStrip.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/DecisionsOffStrip',
		component: DecisionsOffStrip,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('status')).toHaveLength(1);
		await expect(canvas.getByText('the decisions toggle is off')).toBeVisible();
		await expect(canvas.getByRole('link', { name: 'Open settings' })).toHaveAttribute(
			'href',
			'/settings/steering#decisions'
		);
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<DecisionsOffStrip layer={{ on: false, reason: 'off: the decisions toggle is off' }} />
			<DecisionsOffStrip layer={{ on: true, reason: null }} />
		</div>
	{/snippet}
</Story>
