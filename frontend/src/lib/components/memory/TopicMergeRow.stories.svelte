<!--
One merged pair by itself. Undoing it moves back one of its two lessons, because the other has been filed
elsewhere since. The lessons stay on their sides and the pair keeps its height.
-->
<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import type { TopicMerge, TopicMergeLesson } from '$lib/api/lessonFiling';
	import TopicMergeRow from './TopicMergeRow.svelte';

	const MERGED: TopicMerge = {
		id: 7,
		project_id: 1,
		from_topic: 'price-list',
		to_topic: 'price-lists',
		status: 'merged',
		found_by: 'same_name',
		probability: 0.94,
		lessons: 2,
		decided_by: 'mike',
		created_at: '2026-12-11T07:30:00Z',
		decided_at: '2026-12-12T01:10:00Z',
		project_path: '/work/pottery',
		from_lessons: 0,
		to_lessons: 3
	};

	const lesson = (id: number, text: string, moved: boolean): TopicMergeLesson => ({
		id,
		topic: 'price-lists',
		kind: 'convention',
		text,
		created_at: '2026-12-01T08:00:00Z',
		moved
	});

	const LESSONS = [
		lesson(412, 'Round every price up to a whole amount.', true),
		lesson(413, 'Print the date on each price list.', true),
		lesson(398, 'Send the price list to the shop before the **first** of the month.', false)
	];

	async function answerAsMike(input: RequestInfo | URL): Promise<Response> {
		const url = String(input);
		const undone: TopicMerge = {
			...MERGED,
			status: 'undone',
			lessons: 1,
			decided_by: 'operator',
			from_lessons: 1,
			to_lessons: 1
		};
		const body = url.endsWith('/lessons') ? LESSONS : url.endsWith('/decision') ? undone : [];
		return new Response(JSON.stringify(body), {
			headers: { 'content-type': 'application/json' }
		});
	}

	function beforeEach(): () => void {
		const real = globalThis.fetch;
		globalThis.fetch = answerAsMike as typeof fetch;
		return () => {
			globalThis.fetch = real;
		};
	}

	const { Story } = defineMeta({
		title: 'Memory/TopicMergeRow',
		component: TopicMergeRow,
		tags: ['autodocs']
	});
</script>

<script lang="ts">
	let merge = $state.raw(MERGED);
	let said = $state('');
</script>

<Story
	name="TopicMergeRow"
	{beforeEach}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const header = canvas.getByRole('button', { name: /^price-list merged into price-lists/ });
		await expect(header).toHaveAttribute('aria-expanded', 'false');
		await expect(header).toHaveTextContent('2 lessons moved');
		await userEvent.click(header);
		await expect(header).toHaveAttribute('aria-expanded', 'true');

		const from = await canvas.findByRole('region', {
			name: 'Moved from price-list · 2 lessons'
		});
		// The row fades in as it opens.
		await waitFor(() =>
			expect(within(from).getByText('Print the date on each price list.')).toBeVisible()
		);
		await expect(
			canvas.getByRole('region', { name: 'Already in price-lists · 1 lesson' })
		).toBeVisible();

		const row = canvasElement.querySelector<HTMLElement>('[data-slot="topic-merge-row"]')!;
		// A finished animation that is still there holds the opening row shut.
		await waitFor(() => expect(row.getAnimations({ subtree: true })).toHaveLength(0));
		const height = row.getBoundingClientRect().height;
		const undone =
			'Merge undone. 1 of 2 lessons went back to price-list; the rest have been filed elsewhere since.';
		await userEvent.click(canvas.getByRole('button', { name: 'Undo the merge' }));
		await expect(await canvas.findByTestId('topic-merge-decided')).toHaveTextContent(undone);
		await expect(canvas.getByTestId('said')).toHaveTextContent(undone);
		await expect(header).toHaveFocus();
		await expect(canvas.getByRole('button', { name: 'Same topic' })).toBeVisible();
		await expect(from).toBeVisible();
		await expect(from).toHaveAccessibleName('price-list · 2 lessons');
		await expect(row.getBoundingClientRect().height).toBeCloseTo(height, 0);
	}}
>
	{#snippet template()}
		<div class="bg-[var(--surface-bg)] p-4">
			<TopicMergeRow
				{merge}
				onAnswered={(next, sentence) => {
					merge = next;
					said = sentence;
				}}
			/>
			<span class="sr-only" data-testid="said">{said}</span>
		</div>
	{/snippet}
</Story>
