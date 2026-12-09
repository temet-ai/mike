<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import InlineMarkdown from './InlineMarkdown.svelte';

	const { Story } = defineMeta({
		title: 'Shared/InlineMarkdown',
		component: InlineMarkdown,
		tags: ['autodocs']
	});

	const STATEMENT =
		'db-perf-check measured `time_spent_builds_running_at_once__session_scope` (read tier) as `regression`: list it in `perf` again';
</script>

<Story
	name="Backticks become code"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		const code = await canvas.findByText('regression');
		await expect(code.tagName).toBe('CODE');
		await expect(canvasElement.textContent).not.toContain('`');
	}}
>
	{#snippet template()}
		<p class="max-w-[640px] font-mono text-sm">
			<InlineMarkdown text={STATEMENT} />
		</p>
	{/snippet}
</Story>
