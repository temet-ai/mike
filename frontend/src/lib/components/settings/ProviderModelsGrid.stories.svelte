<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect } from 'storybook/test';
	import ProviderModelsGrid from './ProviderModelsGrid.svelte';
	import type { SettingMeta } from '$lib/api/settings';

	const { Story } = defineMeta({
		title: 'Routes/Settings/detail/ProviderModelsGrid',
		component: ProviderModelsGrid,
		tags: ['autodocs']
	});

	const MODELS: Record<string, [string, string, string]> = {
		claude: ['claude/haiku', 'claude/sonnet', 'claude/opus'],
		openrouter: ['google/gemini-3.5-flash-lite', 'google/gemini-3.8-flash', 'openai/gpt-5.6-luna'],
		codex: ['codex/gpt-6-luna', 'codex/gpt-6-sol', 'codex/gpt-6.1-sol'],
		agy: ['agy/gemini-4-hydrogen-low', 'agy/gemini-4-hydrogen-medium', 'agy/gemini-4-hydrogen-high']
	};
	const TIERS = ['fast', 'standard', 'strong'] as const;

	const settings = Object.entries(MODELS).flatMap(([provider, models]) =>
		TIERS.map(
			(tier, i) =>
				({
					key: `llm.provider_models.${provider}.${tier}`,
					label: `${provider}, ${tier} tier`,
					description: '',
					group: 'LLM provider',
					kind: 'string',
					scope: 'global',
					applies: 'next_cycle',
					default: models[i]!,
					value: models[i]!
				}) as SettingMeta
		)
	);
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getAllByRole('textbox').length).toBe(12);
		await expect(canvas.getByLabelText('Claude Fast model')).toHaveValue('claude/haiku');
		// Each tier names its roles once, in its column header.
		await expect(canvas.getAllByText(/turn judge/).length).toBe(1);
		await expect(canvas.getByText(/session judge, lesson proposer/)).toBeInTheDocument();
	}}
>
	{#snippet template()}
		<div style="max-width:870px;">
			<ProviderModelsGrid title="LLM provider" id="llm-provider" {settings} />
		</div>
	{/snippet}
</Story>
