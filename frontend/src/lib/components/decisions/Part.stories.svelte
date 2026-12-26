<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';

	import { Button } from '$lib/components/ui/button';
	import Part from './Part.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/Part',
		component: Part,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByRole('region', { name: 'What it decides' })).toBeVisible();
		await expect(canvas.getByRole('button', { name: 'About What it decides' })).toBeVisible();
		await expect(canvas.getByRole('button', { name: 'Change it' })).toBeVisible();
		const heights = [...canvasElement.querySelectorAll('.part__head')].map(
			(head) => head.getBoundingClientRect().height
		);
		await expect(heights[1]).toBe(heights[0]);
	}}
>
	{#snippet template()}
		<div class="w-[600px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<Part title="What it decides" help="What this part is about.">
					<p>Is this lesson about the work the prompt asks for?</p>
				</Part>
				<Part title="With a button" help="The heading is as high as the one above.">
					{#snippet actions()}
						<Button variant="outline" size="sm">Change it</Button>
					{/snippet}
					<p>What the button is about.</p>
				</Part>
			</div>
		</div>
	{/snippet}
</Story>
