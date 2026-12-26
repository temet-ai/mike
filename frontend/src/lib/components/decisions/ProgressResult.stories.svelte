<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import ProgressResult from './ProgressResult.svelte';

	const { Story } = defineMeta({
		title: 'Decisions/ProgressResult',
		component: ProgressResult,
		tags: ['autodocs']
	});
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const tone = (text: string) =>
			canvas.getByText(text).closest('[data-slot="status-mark"]')?.getAttribute('data-tone');
		await expect(tone('Chosen')).toBe('success');
		// It was chosen once, so it is no longer green.
		await expect(tone('Chosen, later replaced')).toBe('quiet');
		await expect(tone("Can't be used: it was changed after it was stored")).toBe('quiet');
		await expect(tone('Not chosen')).toBe('quiet');
		// Nothing it answers is used yet, so it is neither green nor given up.
		await expect(tone('On trial')).toBe('strong');
		await expect(canvas.getByText('answers nothing yet')).toBeVisible();
		await expect(tone('Too few cases')).toBe('quiet');
	}}
>
	{#snippet template()}
		<div class="flex w-[420px] flex-col gap-2 bg-[var(--surface-card)] p-4">
			<ProgressResult fit={{ decision: 'activated' }} />
			<ProgressResult fit={{ decision: 'activated' }} note="later replaced" />
			<ProgressResult
				fit={{ decision: 'activated', unusable: 'it was changed after it was stored' }}
			/>
			<ProgressResult fit={{ decision: 'kept' }} />
			<div><ProgressResult fit={{ decision: 'candidate' }} note="answers nothing yet" under /></div>
			<ProgressResult fit={{ decision: 'insufficient' }} />
		</div>
	{/snippet}
</Story>
