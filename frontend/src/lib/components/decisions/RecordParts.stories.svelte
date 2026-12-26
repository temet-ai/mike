<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, waitFor } from 'storybook/test';
	import type { RecordDetail } from '$lib/api/decisions';
	import { recordFixture } from '$lib/decisions/__fixtures__/records';
	import RecordParts from './RecordParts.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/RecordParts',
		component: RecordParts,
		tags: ['autodocs']
	});

	const long = 'The reply names the port and asks for the page to be looked at next. '.repeat(120);
	const topics = Object.fromEntries(
		Array.from({ length: 60 }, (_, i) => [`topic-${i + 10}`, `lessons about subject ${i + 10}`])
	);
	const records: RecordDetail[] = [
		recordFixture({ facts: { reply: long } }),
		recordFixture({
			facts: { topics: Object.keys(topics) },
			questions: {
				parent: { type: 'choice', instructions: 'Which topic is it?', criteria: topics }
			}
		}),
		recordFixture()
	];
	let shown = $state(0);
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const ends = () =>
			[...canvasElement.querySelectorAll('.side')].map((side) =>
				Math.max(...[...side.children].map((part) => part.getBoundingClientRect().bottom))
			);
		for (const i of records.keys()) {
			shown = i;
			await waitFor(() =>
				expect(canvasElement.querySelector(`[data-shown="${i}"]`)).toBeInTheDocument()
			);
			await expect(canvasElement.querySelectorAll('[data-part]')).toHaveLength(5);
			const [left = 0, right = 0] = ends();
			await expect(Math.abs(left - right)).toBeLessThan(160);
		}
		// The long list went to the full width, the long facts did not.
		shown = 1;
		await waitFor(() =>
			expect(canvasElement.querySelector('.parts > [data-part="answers"]')).toBeInTheDocument()
		);
		shown = 0;
		await waitFor(() =>
			expect(canvasElement.querySelector('.parts > [data-part="answers"]')).toBeNull()
		);
	}}
>
	{#snippet template()}
		<div class="w-[1172px] bg-[var(--surface-bg)] p-4">
			{#key shown}
				<div class="edge mech-group" data-shown={shown}>
					<RecordParts record={records[shown] as RecordDetail} />
				</div>
			{/key}
		</div>
	{/snippet}
</Story>
