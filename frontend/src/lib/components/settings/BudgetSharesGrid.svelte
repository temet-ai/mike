<script lang="ts">
	import type { Snippet } from 'svelte';
	import Field from '$lib/components/ui/field/field.svelte';
	import type { SettingMeta, SettingValue } from '$lib/api/settings';
	import { SETTING_COPY } from '$lib/settings/settingCopy';
	import SettingsSection from './SettingsSection.svelte';

	/** The LLM budget section: the shares as one grid, their total beside the title. */
	interface Props {
		title: string;
		id: string;
		help?: string;
		settings: SettingMeta[];
		loading?: Record<string, boolean>;
		error?: Record<string, string | null>;
		onSave?: (key: string, value: SettingValue) => void;
		children?: Snippet;
	}

	const { title, id, help, settings, loading = {}, error = {}, onSave, children }: Props = $props();

	const total = $derived(settings.reduce((sum, s) => sum + (Number(s.value) || 0), 0));

	function name(s: SettingMeta): string {
		return s.label.replace(/^Budget share:\s*/, '').replace(/\s*\(%\)$/, '');
	}

	function save(s: SettingMeta, event: Event): void {
		const raw = parseFloat((event.currentTarget as HTMLInputElement).value);
		if (!isNaN(raw) && raw !== s.value) onSave?.(s.key, raw);
	}
</script>

<SettingsSection {title} {id} {help} level="h3">
	{#snippet action()}
		{#if settings.length > 0}
			<span class="bsg-total" role="status" class:bsg-total--over={total > 100}>
				{total} of 100 reserved
			</span>
		{/if}
	{/snippet}
	{#if settings.length > 0}
		<div class="bsg" data-slot="budget-shares-grid">
			<ul class="bsg-grid" role="list">
				{#each settings as s (s.key)}
					<li class="bsg-cell" id={`setting-${s.key}`} title={SETTING_COPY[s.key]?.description}>
						<label class="bsg-name" for={`bsg-${s.key}`}>{name(s)}</label>
						<span class="bsg-input">
							<Field
								id={`bsg-${s.key}`}
								type="number"
								class="bsg-field"
								value={String(s.value ?? '')}
								min="0"
								max="100"
								step="1"
								disabled={loading[s.key] ?? false}
								aria-invalid={error[s.key] ? true : undefined}
								onblur={(e: Event) => save(s, e)}
							/>
							<span class="bsg-pct" aria-hidden="true">%</span>
						</span>
						{#if error[s.key]}<span class="bsg-error" role="alert">{error[s.key]}</span>{/if}
					</li>
				{/each}
			</ul>
		</div>
	{/if}
	{@render children?.()}
</SettingsSection>

<style>
	.bsg {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		padding: 14px 20px;
		background: var(--surface-card);
	}
	.bsg-grid {
		display: grid;
		grid-template-columns: repeat(3, minmax(0, 1fr));
		gap: var(--space-3) var(--space-6);
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.bsg-cell {
		display: flex;
		flex-wrap: wrap;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-2);
	}
	.bsg-name {
		font-size: var(--text-sm);
		font-weight: 600;
		color: var(--text-strong);
	}
	.bsg-input {
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
	}
	.bsg-input :global(.bsg-field) {
		inline-size: 5rem;
	}
	.bsg-pct {
		color: var(--text-3);
		font-size: var(--text-xs);
		font-family: var(--font-machine);
	}
	.bsg-total {
		color: var(--text-3);
		font-size: var(--text-sm);
		font-family: var(--font-mono);
	}
	.bsg-total--over {
		color: var(--status-warning-fg);
	}
	.bsg-error {
		flex-basis: 100%;
		color: var(--status-danger-fg);
		font-size: var(--text-xs);
	}
</style>
