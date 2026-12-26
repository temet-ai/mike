<script lang="ts" module>
	import type { SettingMeta } from '$lib/api/settings';

	export const DECISIONS_GROUP = 'Decisions';
	export const DECISIONS_FEATURE = 'decisions';

	export function decisionsSettings(settings: readonly SettingMeta[]): SettingMeta[] {
		return settings.filter((s) => s.group === DECISIONS_GROUP && !s.key.endsWith('.mode'));
	}
</script>

<script lang="ts">
	import { resolve } from '$app/paths';
	import { Button } from '$lib/components/ui/button';
	import AppliesTag from '$lib/components/ui/applies-tag/applies-tag.svelte';
	import type { FeatureDto, SettingValue } from '$lib/api/settings';
	import { FEATURE_COPY } from '$lib/settings/featureCopy';
	import FeatureToggleRow from './FeatureToggleRow.svelte';
	import SettingRow from './SettingRow.svelte';
	import SettingsSection from './SettingsSection.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';

	interface Props {
		features: FeatureDto[];
		settings: SettingMeta[];
		rowLoading?: Record<string, boolean>;
		rowError?: Record<string, string | null>;
		onToggleFeature?: (key: string, enabled: boolean) => void;
		onSaveSetting?: (key: string, value: SettingValue) => void;
	}

	const {
		features,
		settings,
		rowLoading = {},
		rowError = {},
		onToggleFeature,
		onSaveSetting
	}: Props = $props();

	const feature = $derived(features.find((f) => f.key === DECISIONS_FEATURE) ?? null);
	const rows = $derived(decisionsSettings(settings));
	const description = FEATURE_COPY[DECISIONS_FEATURE]?.description ?? '';
</script>

<SettingsSection title="Decisions" id="decisions" testId="decisions-settings">
	{#snippet action()}
		<Tooltip text="A change applies to the next decision; nothing needs a restart.">
			<AppliesTag>Next decision</AppliesTag>
		</Tooltip>
	{/snippet}
	{#if feature !== null}
		<FeatureToggleRow
			name={DECISIONS_FEATURE}
			label="Enabled"
			{description}
			enabled={feature.enabled}
			loading={rowLoading[DECISIONS_FEATURE] ?? false}
			error={rowError[DECISIONS_FEATURE] ?? null}
			onToggle={(v) => onToggleFeature?.(DECISIONS_FEATURE, v)}
		/>
	{/if}
	{#each rows as setting (setting.key)}
		<SettingRow
			{setting}
			loading={rowLoading[setting.key] ?? false}
			error={rowError[setting.key] ?? null}
			onSave={(key, value) => onSaveSetting?.(key, value)}
		/>
	{/each}
	<div class="points" id="decision-points">
		<div>
			<span class="points__label">Decision points</span>
			<p class="points__desc">The mode and the results of each point.</p>
		</div>
		<Button variant="outline" size="sm" href={resolve('/decisions')}>Open</Button>
	</div>
</SettingsSection>

<style>
	/* The measures of SettingRow, for a row that holds a link instead of a setting. */
	.points {
		display: flex;
		align-items: flex-start;
		justify-content: space-between;
		gap: var(--space-4);
		padding: 14px 20px;
		background: var(--surface-card);
		scroll-margin-top: 60px;
	}
	.points:hover {
		background: var(--surface-2);
	}
	.points__label {
		color: var(--text-strong);
		font-size: var(--text-md);
		font-weight: var(--weight-display);
	}
	.points__desc {
		margin: 4px 0 0;
		color: var(--text-2);
		font-size: var(--text-sm);
		line-height: 1.6;
	}
</style>
