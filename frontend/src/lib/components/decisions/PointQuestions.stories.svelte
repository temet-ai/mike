<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { detailFixture, NOW } from '$lib/decisions/__fixtures__/points';
	import PointQuestions from './PointQuestions.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/PointQuestions',
		component: PointQuestions,
		tags: ['autodocs']
	});

	/** Two versions with their text, one nobody has asked yet, a replaced one, and one without its text. */
	const base = detailFixture('supply_verdict');
	const point = {
		...base,
		variants: [...base.variants, 'supply_verdict_v7'],
		questions: [
			...(base.questions ?? [])
				.map((set) => ({ ...set, question_set: 'supply_verdict_v2' }))
				.slice(1),
			...(base.questions ?? [])
		],
		versions: [
			...base.versions,
			...base.versions.map((row, at) => ({ ...row, question_set: `supply_verdict_v${at + 3}` }))
		]
	};
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('heading')).toHaveLength(5);
		const versions = canvas
			.getAllByRole('region', { name: /^supply_verdict/ })
			.map((set) => set.getAttribute('aria-label'));
		await expect(versions.at(-1)).toBe('supply_verdict_v2');
		await expect(canvas.getByText(/^replaced, last asked/)).toBeVisible();
		await expect(canvas.getByText('supply_verdict_v7')).toBeVisible();
		await expect(canvas.getByRole('table', { name: 'Versions asked' })).toBeVisible();
		await expect(canvas.getAllByText('Part of it.')).toHaveLength(3);
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<PointQuestions {point} days={7} now={NOW} />
			</div>
		</div>
	{/snippet}
</Story>
