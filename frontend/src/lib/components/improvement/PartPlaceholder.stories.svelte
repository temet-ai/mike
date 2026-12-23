<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import PartPlaceholder from './PartPlaceholder.svelte';

	const { Story } = defineMeta({
		title: 'Improvement/PartPlaceholder',
		component: PartPlaceholder,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	args={{ label: 'Loading the trend…' }}
	play={async ({ canvas, canvasElement }) => {
		await expect(canvas.getByRole('status')).toHaveTextContent('Loading the trend…');
		await expect(canvasElement.querySelectorAll('[data-slot="skeleton"]')).toHaveLength(3);
	}}
>
	{#snippet template(args)}
		<div class="edge mech-group w-96">
			<div class="band-body pt-3"><PartPlaceholder {...args} /></div>
		</div>
	{/snippet}
</Story>
