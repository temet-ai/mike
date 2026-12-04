<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { within, expect } from 'storybook/test';
	import BudgetSharesGrid from './BudgetSharesGrid.svelte';
	import type { SettingMeta } from '$lib/api/settings';

	const { Story } = defineMeta({
		title: 'Routes/Settings/detail/BudgetSharesGrid',
		component: BudgetSharesGrid,
		tags: ['autodocs']
	});

	function share(role: string, label: string, value: number): SettingMeta {
		return {
			key: `llm.budget.${role}.share_pct`,
			label: `Budget share: ${label} (%)`,
			description: '',
			group: 'LLM budget',
			kind: 'int',
			scope: 'global',
			applies: 'next_cycle',
			default: value,
			value,
			min_i64: 0,
			max_i64: 100
		} as SettingMeta;
	}

	const settings = [
		share('steerer', 'steerer', 25),
		share('session_judge', 'session judge', 15),
		share('judge_worker', 'turn judge', 20),
		share('eval', 'evaluation', 0)
	];
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('60 of 100 reserved')).toBeInTheDocument();
		await expect(canvas.getByLabelText('steerer')).toBeInTheDocument();
	}}
>
	{#snippet template()}
		<div style="max-width:870px;">
			<BudgetSharesGrid title="LLM budget" id="llm-budget" {settings} />
		</div>
	{/snippet}
</Story>
