<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect, userEvent } from 'storybook/test';
	import FeatureToggleRow from './FeatureToggleRow.svelte';

	const { Story } = defineMeta({
		title: 'Routes/Settings/detail/FeatureToggleRow',
		component: FeatureToggleRow,
		tags: ['autodocs']
	});
</script>

<script lang="ts">
	let enabled = $state(true);
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const wide = canvasElement.querySelector<HTMLElement>('[data-frame="wide"]')!;
		const narrow = canvasElement.querySelector<HTMLElement>('[data-frame="narrow"]')!;
		const canvas = within(wide);
		// A long label wraps inside a narrow frame instead of overflowing, and no ON/OFF word shows.
		const narrowRow = narrow.querySelector<HTMLElement>('.cfg-toggle-row')!;
		await expect(narrowRow.scrollWidth).toBeLessThanOrEqual(narrowRow.clientWidth);
		await expect(within(canvasElement).queryByText(/^(ON|OFF)$/)).not.toBeInTheDocument();
		const sw = canvas.getByRole('switch');
		await expect(sw.getAttribute('aria-checked')).toBe('true');
		await userEvent.click(sw);
		await expect(sw.getAttribute('aria-checked')).toBe('false');
		await userEvent.click(sw);
		await expect(sw.getAttribute('aria-checked')).toBe('true');
	}}
>
	{#snippet template()}
		<div style="max-width:600px;" data-frame="wide">
			<FeatureToggleRow
				name="steerer"
				label="steerer"
				description="The steerer fleet evaluates every turn of enrolled sessions against configured drive topics and nudges the session back on track when it drifts."
				{enabled}
				onToggle={(v) => (enabled = v)}
			/>
		</div>
		<div style="width:20rem;" data-frame="narrow">
			<FeatureToggleRow
				name="tether_filter"
				label="tether applies filter rules and compositions"
				description="tether applies the filter rules and compositions, and mike stops applying them to that session."
				enabled={true}
			/>
		</div>
	{/snippet}
</Story>
