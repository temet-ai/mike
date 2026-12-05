<script lang="ts">
	import { AlertCircle, ArrowRight, Wrench } from '@lucide/svelte';
	import ClassChip from './ClassChip.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import type { PromptCatalogueRowViewModel } from '$lib/prompts/catalogueRow';
	import type { PromptModelBreakdown } from '$lib/types';

	interface Props {
		row: PromptCatalogueRowViewModel;
		modelBreakdown?: PromptModelBreakdown[];
	}

	let { row, modelBreakdown }: Props = $props();

	const MAX_MODEL_CHIPS = 3;
	const hiddenModels = $derived(modelBreakdown?.slice(MAX_MODEL_CHIPS) ?? []);
</script>

<a
	href={row.href}
	class="catalogue-row group flex items-center gap-3 rounded-md border border-[var(--border-subtle)] bg-[var(--surface-bg)] px-3 py-2.5 outline-none transition-colors hover:border-[var(--interactive-active-border)] hover:bg-[var(--surface-2)] focus-visible:ring-1 focus-visible:ring-[var(--interactive-active-border)]"
	data-slot="prompt-catalogue-row"
	data-state={row.state}
	aria-label={`${row.actionLabel} — ${row.displayName}`}
>
	{#if row.isHumanizedReason}
		<AlertCircle class="size-3.5 shrink-0 text-[var(--status-warning-fg)]" aria-hidden="true" />
		<span class="text-label whitespace-nowrap text-[var(--text-2)]">{row.displayName}</span>
	{:else}
		<span class="shrink-0"><ClassChip label={row.displayName} /></span>
	{/if}

	{#if row.state !== 'registered'}
		<span class="badge-nx shrink-0 whitespace-nowrap {row.badgeClass}">
			<span class="badge-nx-dot"></span>
			{row.badgeText}
		</span>
	{/if}

	{#if modelBreakdown && modelBreakdown.length > 0}
		<span class="model-identity" data-slot="prompt-catalogue-row-models">
			{#each modelBreakdown.slice(0, MAX_MODEL_CHIPS) as m, i (m.model ?? `unknown-${i}`)}
				<span class="model-chip" title={m.model ?? undefined}>
					{m.model?.replace(/^claude-/, '') ?? '(unknown model)'}{#if modelBreakdown.length > 1}
						&nbsp;· {m.count.toLocaleString('en-US')}{/if}
				</span>
			{/each}
			{#if hiddenModels.length > 0}
				<Tooltip
					text={hiddenModels
						.map((m) => `${m.model ?? '(unknown model)'} · ${m.count.toLocaleString('en-US')}`)
						.join(', ')}
				>
					<span class="model-chip">+{hiddenModels.length}</span>
				</Tooltip>
			{/if}
		</span>
	{/if}

	{#if row.firingRuleCount > 0}
		<Tooltip
			text={`${row.firingRuleCount} filter rule${row.firingRuleCount > 1 ? 's' : ''} rewrote this shape`}
		>
			<Wrench class="size-3.5 shrink-0 text-[var(--text-3)]" aria-hidden="true" />
		</Tooltip>
	{/if}

	<span class="ml-auto shrink-0 whitespace-nowrap font-mono text-xs text-[var(--text-1)]">
		{#if row.observationCount === null}
			—
		{:else}
			{row.observationCount.toLocaleString('en-US')}
			{row.observationCount === 1 ? 'request' : 'requests'}{#if row.lastSeenLabel}
				&nbsp;· {row.lastSeenLabel}{/if}
		{/if}
	</span>

	<span
		class="row-action inline-flex shrink-0 items-center gap-1 whitespace-nowrap text-label text-[var(--text-3)] transition-colors group-hover:text-[var(--interactive-active-fg)]"
	>
		{row.actionLabel}
		<ArrowRight class="size-3.5 shrink-0" aria-hidden="true" />
	</span>
</a>

<style>
	.catalogue-row {
		text-decoration: none;
	}

	/* The action shows on hover or keyboard focus; its slot stays reserved so the row never reflows. */
	.row-action {
		opacity: 0;
		transition: opacity var(--dur-1) var(--ease-snap);
	}
	.catalogue-row:hover .row-action,
	.catalogue-row:focus-visible .row-action {
		opacity: 1;
	}

	.model-identity {
		display: inline-flex;
		min-width: 0;
		flex-wrap: nowrap;
		gap: 4px;
		flex: 0 1 auto;
	}
	.model-chip {
		font-family: 'JetBrains Mono Variable', ui-monospace, monospace;
		font-size: var(--text-label);
		color: var(--text-3);
		background: var(--surface-2);
		border: 1px solid var(--border-subtle);
		border-radius: 3px;
		padding: 1px 5px;
		white-space: nowrap;
	}
</style>
