<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';

	import StateGlyph from './StateGlyph.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/StateGlyph',
		component: StateGlyph,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		for (const word of ['Learned', 'Rule', 'Unresolved', 'Inactive'])
			await expect(canvas.getByText(word)).toBeInTheDocument();
		const boxes = [...canvasElement.querySelectorAll('[data-slot="state-glyph"]')];
		await expect(boxes.map((box) => box.getBoundingClientRect().width)).toEqual([13, 13, 13, 13]);
	}}
>
	{#snippet template()}
		<div class="w-[200px] bg-[var(--surface-bg)] p-4">
			<StateGlyph state="learned" />
			<StateGlyph state="rule" />
			<StateGlyph state="unresolved" />
			<StateGlyph state="inactive" />
		</div>
	{/snippet}
</Story>
