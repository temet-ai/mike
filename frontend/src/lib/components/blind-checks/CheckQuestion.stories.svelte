<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import { longCheckFixture } from './__fixtures__/blindChecks';
	import CheckQuestion from './CheckQuestion.svelte';

	const { Story } = defineMeta({
		title: 'Blind checks/CheckQuestion',
		component: CheckQuestion,
		tags: ['autodocs']
	});
	const { instructions } = longCheckFixture().question;
	const long = Array.from({ length: 6 }, () => instructions).join('\n\n');
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const scroller = await within(canvasElement).findByRole('group', { name: 'The question' });
		await expect(scroller).toHaveAttribute('tabindex', '0');
		await expect(scroller.scrollHeight).toBeGreaterThan(scroller.clientHeight);
		await expect(scroller.textContent?.trim()).toBe(long);
	}}
>
	{#snippet template()}
		<div class="w-[480px] bg-[var(--surface-card)]">
			<CheckQuestion instructions={long} />
		</div>
	{/snippet}
</Story>
