<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { LEARNED_CASES } from '$lib/decisions/__fixtures__/points';
	import RequirementTable from './RequirementTable.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RequirementTable',
		component: RequirementTable,
		tags: ['autodocs']
	});
	const [first, ...rest] = LEARNED_CASES.lesson_by_mike().needs;
	const needs = first ? [{ ...first, have: null }, ...rest] : [];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('not recorded')).toBeVisible();
		for (const text of [
			'needs 100',
			'88',
			'4 of 30',
			'It would hold back lessons that sessions used'
		])
			await expect(canvas.getByText(text)).toBeVisible();
	}}
>
	{#snippet template()}
		<div class="w-[1138px] bg-[var(--surface-card)] p-4">
			<RequirementTable label="What this fit was measured by" {needs} />
		</div>
	{/snippet}
</Story>
