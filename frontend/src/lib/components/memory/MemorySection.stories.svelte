<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import MemorySection from './MemorySection.svelte';

	const PER_PAGE = 4;
	const LESSONS = Array.from({ length: 11 }, (_, i) => `Lesson ${i + 1}`);

	const { Story } = defineMeta({
		title: 'Memory/MemorySection',
		component: MemorySection,
		tags: ['autodocs']
	});
</script>

<script lang="ts">
	let page = $state(1);
	const shown = $derived(LESSONS.slice((page - 1) * PER_PAGE, page * PER_PAGE));

	async function show(next: number): Promise<void> {
		if (next === 3) throw new Error('mike is starting');
		page = next;
	}
</script>

<Story
	name="MemorySection"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByRole('region', { name: 'Lessons' })).toBeInTheDocument();
		await expect(canvas.getByText('11 lessons')).toBeInTheDocument();
		await expect(canvas.getByRole('button', { name: 'About Lessons' })).toBeInTheDocument();

		// Read to the bottom: the heading and its pager are still in view, and the next page opens at its top.
		const scroller = canvasElement.querySelector<HTMLElement>('[data-scroller]')!;
		const section = canvas.getByRole('region', { name: 'Lessons' });
		const topOf = (el: Element) =>
			el.getBoundingClientRect().top - scroller.getBoundingClientRect().top;
		scroller.scrollTop = scroller.scrollHeight;
		await waitFor(() => expect(topOf(section)).toBeLessThan(0));
		const next = canvas.getByRole('button', { name: 'Next page of Lessons' });
		await expect(topOf(next)).toBeGreaterThan(0);
		await expect(topOf(next)).toBeLessThan(scroller.clientHeight);
		await userEvent.click(next);
		await expect(await canvas.findByText('Lesson 5')).toBeInTheDocument();
		await expect(canvas.queryByText('Lesson 4')).toBeNull();
		await waitFor(() => expect(topOf(section)).toBeGreaterThanOrEqual(0));

		// A page that cannot be read says so and leaves the page shown as it was.
		await userEvent.click(next);
		await expect(await canvas.findByRole('alert')).toHaveTextContent(
			'Page 3 did not load: mike is starting'
		);
		await expect(canvas.getByText('Lesson 5')).toBeInTheDocument();
	}}
>
	{#snippet template()}
		<div data-scroller class="h-[420px] overflow-y-auto bg-[var(--surface-bg)] p-4">
			<MemorySection
				title="Lessons"
				hint="What earlier sessions recorded for the next ones."
				noun="lesson"
				total={LESSONS.length}
				{page}
				perPage={PER_PAGE}
				onPage={show}
			>
				<ul class="flex flex-col gap-3" role="list">
					{#each shown as lesson (lesson)}
						<li class="h-32 border border-[var(--border-subtle)] p-3 text-sm text-[var(--text-1)]">
							{lesson}
						</li>
					{/each}
				</ul>
			</MemorySection>
		</div>
	{/snippet}
</Story>
