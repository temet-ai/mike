<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, within } from 'storybook/test';
	import type { FeatureDto, SettingMeta } from '$lib/api/settings';
	import DecisionsSettings from './DecisionsSettings.svelte';

	const onToggleFeature = fn();
	const onSaveSetting = fn();

	const FEATURES: FeatureDto[] = [
		{ key: 'decisions', enabled: true, scope: 'global', applies: 'immediate' }
	];

	function setting(
		key: string,
		kind: SettingMeta['kind'],
		value: SettingMeta['value'],
		label: string,
		description: string,
		extra: Partial<SettingMeta> = {}
	): SettingMeta {
		return {
			key,
			group: 'Decisions',
			kind,
			scope: 'global',
			applies: 'next_message',
			default: value,
			value,
			label,
			description,
			...extra
		};
	}

	const SETTINGS: SettingMeta[] = [
		setting(
			'decisions.claude_plan_share_pct',
			'int',
			80,
			'Claude plan left to sessions (percent used)',
			"mike's background work on Claude stops when this share of the plan is used.",
			{ min_i64: 1, max_i64: 100 }
		),
		setting(
			'local_answers.model',
			'string',
			'qwen3-4b-decisions-2',
			'Name of the local model',
			'The model that answers every decision point.',
			{ max_len: 200 }
		),
		setting(
			'decisions.turn_judge.mode',
			'enum',
			'on',
			'Turn judge mode',
			'Mode of one decision point.',
			{
				enum_variants: ['off', 'shadow', 'on']
			}
		)
	];

	const { Story } = defineMeta({
		title: 'Settings/DecisionsSettings',
		component: DecisionsSettings,
		tags: ['autodocs'],
		argTypes: { features: { control: false }, settings: { control: false } }
	});
</script>

<Story
	name="Default"
	tags={['interactive']}
	args={{ features: FEATURES, settings: SETTINGS, onToggleFeature, onSaveSetting }}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByText('Enabled')).toBeVisible();
		const share = canvas.getByDisplayValue('80') as HTMLInputElement;
		await expect(share.type).toBe('number');
		await expect(canvas.getByDisplayValue('qwen3-4b-decisions-2')).toBeVisible();
		await expect(canvas.queryByText('Turn judge mode')).toBeNull();
		const row = canvasElement.querySelector<HTMLElement>('#decision-points')!;
		await expect(within(row).getByRole('link', { name: 'Open' })).toHaveAttribute(
			'href',
			'/decisions'
		);
		await userEvent.click(canvas.getByRole('switch'));
		await expect(onToggleFeature).toHaveBeenCalledWith('decisions', false);
	}}
>
	{#snippet template(args)}
		<div style="width: 44rem; background: var(--surface-bg); padding: var(--space-4);">
			<DecisionsSettings {...args} />
		</div>
	{/snippet}
</Story>
