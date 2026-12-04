<script lang="ts">
	import { TriangleAlert, CircleDashed, CircleOff, ArrowRight } from '@lucide/svelte';
	import { resolve } from '$app/paths';
	import CapabilityJobRows from './CapabilityJobRows.svelte';
	import SettingsSection from './SettingsSection.svelte';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import type { CapabilityRow, CapabilityState } from '$lib/api/capabilities';

	interface Props {
		capabilities: CapabilityRow[];
	}

	const { capabilities }: Props = $props();

	// Active rows carry no mark: only the rows that differ say so.
	const MARK = {
		degraded: { icon: TriangleAlert, tone: 'warning', label: 'degraded' },
		inert: { icon: CircleDashed, tone: 'warning', label: 'inert' },
		off: { icon: CircleOff, tone: 'quiet', label: 'off' }
	} as const;

	const CONFIG_PAGE: Record<
		string,
		{ href: '/settings/steering' | '/settings/embedding' | '/settings/flagging'; label: string }
	> = {
		steering: { href: '/settings/steering', label: 'Steering settings' },
		semantic_recall: { href: '/settings/embedding', label: 'Embedding settings' },
		weasel_intercept: { href: '/settings/flagging', label: 'Flagging settings' }
	};
</script>

<SettingsSection title="Capability status" id="capability-status" testId="capability-panel">
	{#snippet description()}
		What each subsystem is doing now. Rows without a mark are working; <strong>inert</strong> means a
		feature reports enabled but does nothing, usually a missing credential or empty config.
	{/snippet}

	{#each capabilities as row (row.id)}
		{@const configPage = CONFIG_PAGE[row.id]}
		<div
			class="cap-row"
			data-testid="capability-row"
			data-capability={row.id}
			data-state={row.state}
		>
			<div class="cap-row-inner">
				<div class="cap-body">
					<div class="cap-label-line">
						<span class="cap-label">{row.label}</span>
						{#if row.state !== 'active'}
							{@const mark = MARK[row.state]}
							<StatusMark icon={mark.icon} tone={mark.tone} label={mark.label} />
						{/if}
					</div>
					{#if row.id === 'llm_worker_lease' || row.id === 'scheduled_jobs'}
						<CapabilityJobRows
							kind={row.id === 'scheduled_jobs' ? 'jobs' : 'lease'}
							detail={row.detail}
							fix={row.fix}
						/>
					{:else}
						<p class="cap-detail">{row.detail}</p>
					{/if}
					{#if row.state !== 'active' && row.fix && row.id !== 'scheduled_jobs'}
						<p class="cap-fix"><span class="cap-fix-lead">Fix:</span> {row.fix}</p>
					{/if}
				</div>

				{#if configPage}
					<a class="cap-config" href={resolve(configPage.href)}>
						{configPage.label}
						<ArrowRight class="size-3" aria-hidden="true" />
					</a>
				{/if}
			</div>
		</div>
	{/each}
</SettingsSection>

<style>
	.cap-row {
		padding: 12px 20px;
		border-bottom: 1px solid var(--border-subtle);
		container-type: inline-size;
	}
	.cap-row:last-child {
		border-bottom: none;
	}
	.cap-row-inner {
		display: flex;
		align-items: flex-start;
		gap: 12px;
	}
	@container (max-width: 460px) {
		.cap-row-inner {
			flex-direction: column;
			align-items: flex-start;
			gap: 8px;
		}
	}

	.cap-label-line {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-2);
	}

	.cap-body {
		display: flex;
		flex-direction: column;
		gap: 3px;
		flex: 1 1 0;
		min-width: 0;
	}
	.cap-label {
		font-family: inherit;
		font-size: 13px;
		font-weight: 600;
		color: var(--text-strong);
	}
	.cap-detail {
		margin: 0;
		font-family: inherit;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-2);
		line-height: 1.55;
		overflow-wrap: break-word;
		word-break: break-word;
	}
	.cap-fix {
		margin: 0;
		font-family: inherit;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--status-warning-fg);
		line-height: 1.55;
		overflow-wrap: break-word;
		word-break: break-word;
	}
	.cap-fix-lead {
		font-weight: 600;
	}

	.cap-config {
		display: inline-flex;
		align-items: center;
		gap: 5px;
		flex-shrink: 0;
		margin-top: 1px;
		font-family: inherit;
		font-size: max(11px, var(--text-floor, 0px));
		font-weight: 600;
		white-space: nowrap;
		color: var(--text-3);
		text-decoration: none;
	}
	.cap-config:hover {
		color: var(--interactive-active-fg);
		text-decoration: underline;
		text-decoration-color: var(--interactive-active-border);
		text-underline-offset: 3px;
	}
	.cap-config:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
		border-radius: 2px;
	}
</style>
