<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import SeatWaits from './SeatWaits.svelte';
	import { ENDED_WORDS, NOW, OPEN_TIME, OPEN_TURN, OPEN_WORDS } from './__fixtures__/waits';

	const { Story } = defineMeta({
		title: 'Fleet/SeatWaits',
		component: SeatWaits,
		tags: ['autodocs'],
		argTypes: { waits: { control: false } }
	});
</script>

<Story
	name="Default"
	tags={['interactive']}
	args={{ waits: [OPEN_TIME, OPEN_TURN, OPEN_WORDS], now: NOW }}
	play={async ({ canvasElement }) => {
		const [open, ended] = Array.from(
			canvasElement.querySelectorAll<HTMLElement>('[data-slot="seat-waits"]')
		) as [HTMLElement, HTMLElement];
		const texts = Array.from(open.querySelectorAll('li')).map((li) =>
			(li.textContent ?? '').replace(/\s+/g, ' ').trim()
		);
		await expect(texts).toHaveLength(3);
		await expect(texts[0]).toContain('a set time at');
		await expect(texts[0]).not.toContain('deadline');
		await expect(texts[1]).toContain('deadline');
		await expect(texts[1]).toContain('the end of a turn of rust-T2 deadline');
		await expect(texts[2]).toContain('last answer not yet,');
		await expect(texts[2]).toContain('two parser tests still fail');
		await expect(ended.textContent).toContain('condition met');
		await expect(ended.textContent).not.toContain('deadline');
	}}
>
	{#snippet template(args)}
		<div
			style="width: 316px; display: flex; flex-direction: column; gap: var(--space-4); background: var(--surface-2); padding: var(--space-3);"
		>
			<SeatWaits {...args} />
			<SeatWaits waits={[ENDED_WORDS]} now={NOW} />
		</div>
	{/snippet}
</Story>
