<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { detailFixture, NOW } from '$lib/decisions/__fixtures__/points';
	import PointEvidence from './PointEvidence.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/PointEvidence',
		component: PointEvidence,
		tags: ['autodocs']
	});

	/** Three sources of a point with twelve answers, as many as a list of messages to choose from. */
	const judge = detailFixture('turn_judge');
	const training = judge.training.flatMap((row, source) =>
		[...Array.from({ length: 11 }, (_, i) => `m${i + 1}`), 'none'].map((target, at) => ({
			...row,
			target,
			window_answered: (at * 7 + source * 3) % 40,
			window_answered_right: Math.max(0, ((at * 7 + source * 3) % 40) - (at % 3))
		}))
	);
	const total = training.reduce((sum, row) => sum + row.window_answered, 0);
	const right = training.reduce((sum, row) => sum + row.window_answered_right, 0);
	const point = {
		...judge,
		training,
		labels: { ...judge.labels, independent: { right, total } }
	};
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('region')).toHaveLength(4);
		await expect(canvas.getByRole('link', { name: 'New blind check' })).toHaveAttribute(
			'href',
			'/decisions/check?point=turn_judge'
		);
		await expect(canvas.getByText('24 for, 4 against')).toBeVisible();
		await expect(canvas.getByText('Claude 88 of 97')).toBeVisible();
		const [first, second] = canvasElement.querySelectorAll('[data-slot="answer-counts"]');
		const lefts = (row?: Element) =>
			[...(row?.children ?? [])].map((cell) => Math.round(cell.getBoundingClientRect().left));
		await expect(lefts(first)).toHaveLength(12);
		await expect(lefts(second)).toEqual(lefts(first));
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			<div class="edge mech-group">
				<PointEvidence {point} now={NOW} />
			</div>
		</div>
	{/snippet}
</Story>
