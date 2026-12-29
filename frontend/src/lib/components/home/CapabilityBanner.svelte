<script lang="ts">
	import { onMount } from 'svelte';
	import { discloseHeight } from '$lib/components/ui/motion';
	import { TriangleAlert, X } from '@lucide/svelte';
	import { getMikeState, type Fact } from '$lib/api/state';
	import { capabilityBannerDismissal } from '$lib/stores/capabilityBannerDismissal.svelte';
	import { localiseUtc } from '$lib/components/settings/capabilityTime';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import { Button } from '$lib/components/ui/button';
	import { resolveAppPath } from '$lib/resolveHref';
	import { alertAction } from './alertActions';

	let alerts = $state<Fact[]>([]);
	let open = $state<Record<string, boolean>>({});

	onMount(() => {
		void getMikeState()
			.then((state) => {
				alerts = state.alerts;
			})
			.catch(() => {
				alerts = [];
			});
	});

	const visible = $derived(
		alerts.filter((a) => !capabilityBannerDismissal.isDismissed(a.id, a.state))
	);
</script>

{#each visible as alert (alert.id + ':' + alert.state)}
	{@const action = alertAction(alert)}
	{@const howTo = alert.fix.trim() !== '' && alert.fix.trim() !== alert.detail.trim()}
	<div
		class="cap-banner"
		data-augmented-ui="tl-clip br-clip border"
		transition:discloseHeight
		role="status"
		aria-live="polite"
		data-slot="capability-banner"
		data-capability={alert.id}
	>
		<div class="cap-banner__icon" aria-hidden="true">
			<TriangleAlert class="size-4" />
		</div>
		<div class="cap-banner__body">
			<div class="cap-banner__head">
				<strong class="cap-banner__title" data-slot="capability-banner-title">
					{alert.known ? `${alert.label} is ${alert.state}` : `${alert.label} not checked yet`}
				</strong>
				<span class="cap-banner__summary">{localiseUtc(alert.detail)}</span>
			</div>
			<div class="cap-banner__actions">
				<Button variant="outline" size="sm" href={resolveAppPath(action.href)}>
					{action.label}
				</Button>
				{#if howTo}
					<Button
						variant="ghost"
						size="sm"
						aria-expanded={open[alert.id] === true}
						onclick={() => (open[alert.id] = !open[alert.id])}
					>
						How to fix
					</Button>
				{/if}
			</div>
			{#if howTo && open[alert.id]}
				<div class="cap-banner__detail cap-banner__howto">
					<MarkdownText text={alert.fix} />
				</div>
			{/if}
		</div>
		<button
			type="button"
			class="cap-banner__dismiss"
			data-motion="hover press"
			aria-label="Dismiss {alert.label} notice"
			onclick={() => capabilityBannerDismissal.dismiss(alert.id, alert.state)}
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
	.cap-banner__actions {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2);
		margin-top: var(--space-1);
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
