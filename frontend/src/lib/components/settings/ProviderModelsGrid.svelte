<script lang="ts">
	import type { Snippet } from 'svelte';
	import Field from '$lib/components/ui/field/field.svelte';
	import type { SettingMeta, SettingValue } from '$lib/api/settings';
	import SettingsSection from './SettingsSection.svelte';
	import NotRunOnLine from './NotRunOnLine.svelte';

	/**
	 * The LLM provider section: one grid of model names, a row per provider and a column per tier.
	 * Each column header names the roles that tier serves, once; the other settings of the group
	 * (the provider choice, the local server) follow as ordinary rows.
	 */
	interface Props {
		title: string;
		id: string;
		settings: SettingMeta[];
		loading?: Record<string, boolean>;
		error?: Record<string, string | null>;
		onSave?: (key: string, value: SettingValue) => void;
		children?: Snippet;
	}

	const { title, id, settings, loading = {}, error = {}, onSave, children }: Props = $props();

	const TIERS = [
		{ id: 'fast', name: 'Fast', roles: 'session judge, lesson proposer, relations adjudicator' },
		{ id: 'standard', name: 'Standard', roles: 'turn judge' },
		{ id: 'strong', name: 'Strong', roles: 'steerers, turn guard labeller, relations proposer' }
	] as const;
	const PROVIDERS = [
		{ id: 'claude', name: 'Claude' },
		{ id: 'openrouter', name: 'OpenRouter' },
		{ id: 'codex', name: 'Codex' },
		{ id: 'agy', name: 'Antigravity' }
	] as const;

	const cell = (provider: string, tier: string): SettingMeta | undefined =>
		settings.find((s) => s.key === `llm.provider_models.${provider}.${tier}`);

	function save(s: SettingMeta, event: Event): void {
		const value = (event.currentTarget as HTMLInputElement).value;
		if (value !== s.value) onSave?.(s.key, value);
	}
</script>

<SettingsSection
	{title}
	{id}
	level="h3"
	help="The model each provider uses for each tier of background role. Which provider a role runs under is set below."
>
	<div
		class="pmg"
		data-slot="provider-models-grid"
		role="group"
		aria-label="Model per provider and tier"
	>
		<div class="pmg-grid">
			<span></span>
			{#each TIERS as tier (tier.id)}
				<div class="pmg-head">
					<span class="pmg-tier">{tier.name}</span>
					<span class="pmg-roles">{tier.roles}</span>
				</div>
			{/each}
			{#each PROVIDERS as provider (provider.id)}
				<span class="pmg-provider">{provider.name}</span>
				{#each TIERS as tier (tier.id)}
					{@const s = cell(provider.id, tier.id)}
					{#if s}
						<div class="pmg-cell" id={`setting-${s.key}`}>
							<Field
								id={`pmg-${s.key}`}
								aria-label="{provider.name} {tier.name} model"
								class="pmg-field"
								value={String(s.value ?? '')}
								disabled={loading[s.key] ?? false}
								aria-invalid={error[s.key] ? true : undefined}
								onblur={(e: Event) => save(s, e)}
							/>
						</div>
					{:else}
						<span></span>
					{/if}
				{/each}
				{#each TIERS as tier (tier.id)}
					{@const s = cell(provider.id, tier.id)}
					{#if s && error[s.key]}
						<p class="pmg-note pmg-error" role="alert">{tier.name}: {error[s.key]}</p>
					{:else if s && s.not_run_on?.length}
						<NotRunOnLine class="pmg-note" rows={s.not_run_on} lead="{tier.name}: not used on" />
					{/if}
				{/each}
			{/each}
		</div>
	</div>
	{@render children?.()}
</SettingsSection>

<style>
	.pmg {
		padding: 14px 20px;
		background: var(--surface-card);
		border-bottom: 1px solid var(--border-subtle);
	}
	.pmg-grid {
		display: grid;
		grid-template-columns: max-content repeat(3, minmax(0, 1fr));
		gap: var(--space-3) var(--space-4);
		align-items: start;
	}
	.pmg-grid :global(.pmg-note) {
		grid-column: 2 / -1;
		margin: calc(-1 * var(--space-2)) 0 0;
	}
	.pmg-head {
		display: flex;
		flex-direction: column;
		gap: 2px;
		align-self: start;
	}
	.pmg-tier {
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--text-strong);
	}
	.pmg-roles {
		font-size: var(--text-xs);
		color: var(--text-3);
		line-height: 1.4;
	}
	.pmg-provider {
		align-self: center;
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--text-strong);
	}
	.pmg-cell {
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}
	.pmg-cell :global(.pmg-field) {
		width: 100%;
		font-family: var(--font-mono);
	}
	.pmg-error {
		color: var(--status-danger-fg);
		font-size: var(--text-xs);
	}
</style>
