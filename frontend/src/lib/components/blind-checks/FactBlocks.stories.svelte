<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import { checkFixture, LONG_NAME } from './__fixtures__/blindChecks';
	import FactBlocks from './FactBlocks.svelte';

	const { Story } = defineMeta({
		title: 'Blind checks/FactBlocks',
		component: FactBlocks,
		tags: ['autodocs']
	});
	const long = LONG_NAME.replaceAll(' ', '_').repeat(20);
	const { last_answer } = checkFixture().facts;
	const facts = { ...checkFixture().facts, long, count: 3, nothing: '', none: null, steps: [1, 2] };
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const shown = [...canvasElement.querySelectorAll<HTMLElement>('[data-fact]')];
		await expect(shown.map((fact) => fact.dataset.fact)).toEqual(Object.keys(facts));
		const textOf = (key: string) => shown.find((fact) => fact.dataset.fact === key)?.textContent;
		await expect(textOf('long')).toContain(long);
		await expect(textOf('last_answer')).toContain(last_answer);
		await expect(textOf('nothing')).toContain('""');
		await expect(textOf('none')).toContain('null');
		await expect(textOf('earlier_messages')).toContain('Do both.');
		// Nothing is cut off, at the side or below.
		for (const text of canvasElement.querySelectorAll('.fact__text')) {
			await expect(text.scrollWidth).toBeLessThanOrEqual(text.clientWidth);
			await expect(text.scrollHeight).toBeLessThanOrEqual(text.clientHeight + 1);
		}
	}}
>
	{#snippet template()}
		<div class="w-[626px] bg-[var(--surface-card)] p-4">
			<FactBlocks {facts} />
		</div>
	{/snippet}
</Story>
