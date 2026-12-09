<script lang="ts">
	import { resolveStatic, type StaticHref } from '$lib/resolveHref';
	import type { NavHref } from '$lib/components/shell/destinationNav';

	export type DestinationGroupAccent = 'overview' | 'levers' | 'insight' | 'system';

	type DestinationHowItWorksHref =
		| '/help/guides/inspecting-requests'
		| '/help/guides/anomalies'
		| '/help/guides/filter-rules'
		| '/help/guides/steering-concepts';

	interface LiveStat {
		value: string;
		label: string;
	}

	interface Props {
		group: DestinationGroupAccent;
		/** The sidebar's name for the page. */
		tag: string;
		stat: LiveStat;
		/** The page the whole card opens. */
		href: NavHref;
		howItWorksHref?: DestinationHowItWorksHref;
	}

	const { group, tag, stat, href, howItWorksHref }: Props = $props();

	const ACCENT_VAR: Record<DestinationGroupAccent, { fg: string; bg: string; border: string }> = {
		overview: {
			fg: 'var(--status-success-fg)',
			bg: 'var(--status-success-bg)',
			border: 'var(--status-success-border)'
		},
		levers: {
			fg: 'var(--status-danger-fg)',
			bg: 'var(--status-danger-bg)',
			border: 'var(--status-danger-border)'
		},
		insight: {
			fg: 'var(--data-teal-fg)',
			bg: 'var(--data-teal-bg)',
			border: 'var(--data-teal-border)'
		},
		system: {
			fg: 'var(--status-info-fg)',
			bg: 'var(--status-info-bg)',
			border: 'var(--status-info-border)'
		}
	};
	const accent = $derived(ACCENT_VAR[group]);
	const openLink = $derived(resolveStatic(href as StaticHref));
</script>

<div
	class="dc"
	data-slot="destination-card"
	data-motion="hover"
	data-augmented-ui="tl-clip br-clip border"
	style="--acc-fg: {accent.fg}; --acc-bg: {accent.bg}; --acc-border: {accent.border}; --aug-border-bg: linear-gradient(135deg, {accent.fg} 0%, {accent.border} 35%, var(--border-default) 70%);"
>
	<a class="dc-main" href={openLink}>
		<span class="dc-tag-backing">
			<span class="dc-tag" data-augmented-ui="tl-clip br-clip border">{tag}</span>
		</span>
		<span class="dc-stat">
			<strong>{stat.value}</strong><span class="dc-stat-label">{stat.label}</span>
		</span>
	</a>
	{#if howItWorksHref}
		<a class="dc-how" href={resolveStatic(howItWorksHref)} aria-label={`How ${tag} works`}>
			How it works
		</a>
	{/if}
</div>

<style>
	.dc {
		--edge-tl: var(--edge-sm);
		--edge-br: var(--edge-md);
		--aug-tl: var(--edge-tl);
		--aug-br: var(--edge-br);
		--aug-border-all: 1px;
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		position: relative;
		min-width: 0;
		background: var(--surface-card);
		padding: calc(var(--edge-tl) + var(--space-1)) calc(var(--edge-br) + var(--space-1))
			calc(var(--edge-br) + var(--space-1)) calc(var(--edge-tl) + var(--space-1));
	}
	.dc:focus-within {
		transform: translateY(calc(-1 * var(--space-1)));
	}
	.dc:hover,
	.dc:focus-within {
		z-index: 1;
		--aug-border-bg: linear-gradient(135deg, var(--acc-fg), var(--border-default) 45%);
	}

	.dc-tag-backing {
		align-self: flex-start;
		display: inline-flex;
		background: var(--surface-card);
	}

	.dc-tag {
		--edge: var(--edge-sm);
		--aug-tl: var(--edge);
		--aug-tr: 0;
		--aug-br: var(--edge);
		--aug-bl: 0;
		--aug-border-all: 1px;
		--aug-border-bg: var(--acc-border);
		font-family: var(--font-display, 'Syne Variable', sans-serif);
		font-weight: 800;
		font-size: var(--text-label);
		text-transform: uppercase;
		letter-spacing: 0.06em;
		color: var(--acc-fg);
		padding: var(--space-1) calc(var(--edge) + var(--space-1));
		background: linear-gradient(0deg, var(--acc-bg), var(--acc-bg)), var(--surface-card);
	}

	.dc-stat {
		display: flex;
		align-items: baseline;
		gap: var(--space-2);
		margin: 0;
		font-size: var(--text-label);
		color: var(--text-2);
		font-variant-numeric: tabular-nums;
	}
	.dc-stat strong {
		font-family: var(--font-display, 'Syne Variable', sans-serif);
		font-size: var(--text-2xl);
		line-height: var(--leading-tight);
		color: var(--text-strong);
		font-weight: var(--weight-display);
	}

	.dc-main {
		display: flex;
		flex-direction: row;
		align-items: center;
		gap: var(--space-4);
		flex: 1 1 auto;
		color: inherit;
		text-decoration: none;
		outline: none;
	}
	.dc-main:focus-visible {
		box-shadow: 0 0 0 2px var(--interactive-focus-ring);
		border-radius: 2px;
	}
	.dc-how {
		position: absolute;
		top: var(--space-2);
		right: var(--space-2);
		font-size: var(--text-label);
		color: var(--text-3);
		text-decoration: none;
		opacity: 0;
		outline: none;
	}
	.dc:hover .dc-how,
	.dc:focus-within .dc-how {
		opacity: 1;
	}
	.dc-how:hover,
	.dc-how:focus-visible {
		color: var(--text-strong);
		text-decoration: underline;
	}
	.dc-how:focus-visible {
		box-shadow: 0 0 0 2px var(--interactive-focus-ring);
		border-radius: 2px;
	}
</style>
