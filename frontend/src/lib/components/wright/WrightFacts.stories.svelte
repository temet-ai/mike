<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import WrightFacts from './WrightFacts.svelte';

	const { Story } = defineMeta({
		title: 'Wright/WrightFacts',
		component: WrightFacts,
		tags: ['autodocs']
	});

	const LONG = `{"timestamp":"2026-11-14T19:27:02Z","level":"WARN","fields":{"message":"slow statement: execution time exceeded alert threshold"}}`;

	/** Two lines of a tool's own words: a list mark and an indent, which are evidence and not markdown. */
	const REFUSED =
		'- refused: `credential_hold.rs` touches credentials, which a repair may not change\n  (see `CREDENTIAL_PATHS`), so src/**/*.rs stays as it is';
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('failures')).toBeVisible();
		await expect(canvas.getByText('3')).toBeVisible();
		await expect(canvas.getByText(LONG)).toBeVisible();
		await expect(canvas.getByText(/"mean_ms": 1448/)).toBeVisible();

		// Code in backticks shows as code, and every other character of the value is there.
		const reason = canvas.getByText('reason').nextElementSibling as HTMLElement;
		await expect([...reason.querySelectorAll('code')].map((el) => el.textContent)).toEqual([
			'credential_hold.rs',
			'CREDENTIAL_PATHS'
		]);
		await expect(reason.textContent?.trim()).toBe(REFUSED.replaceAll('`', ''));
	}}
>
	{#snippet template()}
		<div style="padding: 16px; max-inline-size: 36rem; background: var(--surface-card);">
			<WrightFacts
				label="Latest evidence"
				facts={{
					failures: 3,
					window: '168 hours',
					reason: REFUSED,
					sample_line: LONG,
					thresholds: { mean_ms: 1448, calls: 9 }
				}}
			/>
		</div>
	{/snippet}
</Story>
