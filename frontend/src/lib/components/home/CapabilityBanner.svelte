<script lang="ts">
	import { onMount } from 'svelte';
	import { discloseHeight } from '$lib/components/ui/motion';
	import { TriangleAlert, X } from '@lucide/svelte';
	import { getCapabilities } from '$lib/api/capabilities';
	import type { CapabilityRow } from '$lib/api/capabilities';
	import { capabilityBannerDismissal } from '$lib/stores/capabilityBannerDismissal.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import DbCostStatement from '$lib/components/settings/DbCostStatement.svelte';
	import { fixAction } from '$lib/components/settings/capabilityFix';
	import { summarizeCapability, openDetail } from '$lib/components/settings/capabilitySummary';
	import { resolveAppPath } from '$lib/resolveHref';
	import { shortFix } from './fixLinks';

	const ELIGIBLE_IDS = new Set([
		'steering',
		'semantic_recall',
		'llm_credit',
		'remote_control_link',
		'llm_role_health',
		'worker_toggles',
		'db_cost',
		'prompt_cache'
	]);

	let rows = $state<CapabilityRow[]>([]);
	let open = $state<Record<string, boolean>>({});

	onMount(() => {
		void getCapabilities()
			.then((all) => {
				rows = all.filter(
					(r) => ELIGIBLE_IDS.has(r.id) && (r.state === 'inert' || r.state === 'degraded')
				);
			})
			.catch(() => {
				rows = [];
			});
	});

	const visibleRows = $derived(
		rows.filter((r) => !capabilityBannerDismissal.isDismissed(r.id, r.state))
	);
</script>

{#each visibleRows as row (row.id + ':' + row.state)}
	{@const summary = summarizeCapability(row.id, row.detail)}
	{@const action = fixAction(row.id)}
	{@const howTo = row.fix !== '' && action !== null && action.href === null}
	{@const expandable = summary !== null || howTo}
	<div
		class="cap-banner"
		data-augmented-ui="tl-clip br-clip border"
		transition:discloseHeight
		role="status"
		aria-live="polite"
		data-slot="capability-banner"
		data-capability={row.id}
	>
		<div class="cap-banner__icon" aria-hidden="true">
			<TriangleAlert class="size-4" />
		</div>
		<div class="cap-banner__body">
			{#snippet headline()}
				<strong class="cap-banner__title" data-slot="capability-banner-title">
					{row.label} is {row.state}
				</strong>
				<span class="cap-banner__summary">{summary ?? row.detail}</span>
			{/snippet}
			{#if expandable}
				<button
					type="button"
					class="cap-banner__head cap-banner__head--toggle"
					aria-expanded={open[row.id] === true}
					onclick={() => (open[row.id] = !open[row.id])}
				>
					{@render headline()}
				</button>
			{:else}
				<div class="cap-banner__head">{@render headline()}</div>
			{/if}
			{#if row.fix}
				<p class="cap-banner__fix">
					<span class="cap-banner__fix-lead">Fix:</span>
					{#if action === null}
						<MarkdownText text={shortFix(row.fix)} />
					{:else if action.href !== null}
						<a class="cap-banner__link" href={resolveAppPath(action.href)}>{action.label}</a>
					{:else}
						<button
							type="button"
							class="cap-banner__link cap-banner__link--button"
							aria-expanded={open[row.id] === true}
							onclick={() => (open[row.id] = !open[row.id])}
						>
							{action.label}
						</button>
					{/if}
				</p>
			{/if}
			{#if expandable && open[row.id]}
				{#if summary !== null && row.id !== 'db_cost'}<p class="cap-banner__detail">
						{openDetail(row.id, row.detail)}
					</p>{/if}
				{#if howTo}
					{#if row.id === 'db_cost'}
						<DbCostStatement detail={row.detail} />
					{:else}
						<div class="cap-banner__detail cap-banner__howto">
							<MarkdownText text={action?.howToText ?? row.fix} />
						</div>
					{/if}
				{/if}
			{/if}
		</div>
		<button
			type="button"
			class="cap-banner__dismiss"
			data-motion="hover press"
			aria-label="Dismiss {row.label} notice"
			onclick={() => capabilityBannerDismissal.dismiss(row.id, row.state)}
			data-slot="capability-banner-dismiss"
		>
			<X class="size-4" aria-hidden="true" />
		</button>
	</div>
{/each}

<style>
	.cap-banner {
		--aug-tl: var(--edge-sm);
		--aug-br: var(--edge-sm);
		--aug-border-all: var(--hairline);
		--aug-border-bg: var(--status-warning-border);
		display: flex;
		align-items: flex-start;
		gap: var(--space-3);
		padding: calc(var(--edge-sm) + var(--space-1)) var(--space-4);
		background: var(--surface-card);
		border-radius: var(--r-tol);
		font-size: var(--text-md);
		margin-bottom: 8px;
	}
	.cap-banner__icon {
		display: flex;
		align-items: center;
		justify-content: center;
		flex-shrink: 0;
		margin-top: 1px;
		color: var(--status-warning-fg);
	}
	.cap-banner__body {
		flex: 1 1 auto;
		min-width: 0;
		display: flex;
		flex-direction: column;
		gap: 2px;
	}
	.cap-banner__head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		column-gap: var(--space-3);
		row-gap: 2px;
		width: 100%;
		padding: 0;
		border: 0;
		background: transparent;
		font: inherit;
		text-align: left;
	}
	.cap-banner__head--toggle {
		cursor: pointer;
	}
	.cap-banner__head--toggle:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.cap-banner__title {
		font-weight: 600;
		color: var(--status-warning-fg);
	}
	.cap-banner__summary {
		flex: 1 1 14rem;
		min-width: 0;
		font-size: 0.75rem;
		color: var(--text-2);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	.cap-banner__detail {
		margin: 0;
		font-size: 0.75rem;
		color: var(--text-2);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	.cap-banner__howto :global(.md-root) {
		font-family: inherit;
		color: inherit;
	}
	.cap-banner__howto :global(.md-p) {
		white-space: normal;
	}
	.cap-banner__fix {
		margin: 0;
		font-size: 0.75rem;
		color: var(--status-warning-fg);
		line-height: 1.5;
		overflow-wrap: anywhere;
	}
	.cap-banner__fix-lead {
		font-weight: 600;
	}
	.cap-banner__fix :global(.md-root),
	.cap-banner__fix :global(.md-p) {
		display: inline;
		font-family: inherit;
		color: inherit;
		white-space: normal;
	}
	.cap-banner__link {
		color: inherit;
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.cap-banner__link--button {
		padding: 0;
		border: 0;
		background: transparent;
		font: inherit;
		cursor: pointer;
	}
	.cap-banner__link:hover {
		color: var(--interactive-active-fg);
	}
	.cap-banner__link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.cap-banner__dismiss {
		display: flex;
		align-items: center;
		justify-content: center;
		flex-shrink: 0;
		width: var(--control-h);
		height: var(--control-h);
		padding: 0;
		border: none;
		background: transparent;
		color: var(--text-2);
		cursor: pointer;
		border-radius: var(--r-tol);
	}
	.cap-banner__dismiss:hover {
		color: var(--text-strong);
		background: var(--surface-2);
	}
	.cap-banner__dismiss:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	@media (pointer: coarse) {
		.cap-banner__dismiss {
			width: calc(var(--control-h-lg) + var(--space-1));
			height: calc(var(--control-h-lg) + var(--space-1));
		}
	}
</style>
