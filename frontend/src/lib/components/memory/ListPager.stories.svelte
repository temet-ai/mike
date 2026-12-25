<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, within } from 'storybook/test';
	import ListPager from './ListPager.svelte';

	const PAGES = 1305;

	const { Story } = defineMeta({
		title: 'Memory/ListPager',
		component: ListPager,
		tags: ['autodocs']
	});
</script>

<script lang="ts">
	let page = $state(1);
</script>

<Story
	name="ListPager"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const pager = canvas.getByRole('navigation', { name: 'Relationships pages' });
		const previous = canvas.getByRole('button', { name: 'Previous page of Relationships' });
		const next = canvas.getByRole('button', { name: 'Next page of Relationships' });
		const typed = canvas.getByRole('textbox', { name: 'Page of Relationships, out of 1305' });
		const width = pager.getBoundingClientRect().width;

		await expect(previous).toHaveAttribute('aria-disabled', 'true');
		await userEvent.click(next);
		await expect(typed).toHaveValue('2');
		previous.focus();
		await userEvent.keyboard('{Enter}{Enter}');
		await expect(typed).toHaveValue('1');
		await expect(previous).toHaveFocus();

		const askFor = async (text: string) => {
			await userEvent.clear(typed);
			await userEvent.type(typed, text);
			await userEvent.tab();
		};
		await askFor('9999');
		await expect(typed).toHaveValue('1305');
		await expect(next).toHaveAttribute('aria-disabled', 'true');
		await expect(pager.getBoundingClientRect().width).toBe(width);
		await askFor('700');
		await expect(typed).toHaveValue('700');
		await askFor('seven');
		await expect(typed).toHaveValue('700');
	}}
>
	{#snippet template()}
		<div class="bg-[var(--surface-bg)] p-4">
			<ListPager
				label="Relationships"
				{page}
				pageCount={PAGES}
				onPage={(next) => {
					page = next;
				}}
			/>
		</div>
	{/snippet}
</Story>
