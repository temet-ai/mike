<script lang="ts">
	import { TriangleAlert, CircleDashed, CircleOff, ArrowRight } from '@lucide/svelte';
	import { resolve } from '$app/paths';
	import CapabilityJobRows from './CapabilityJobRows.svelte';
	import DisclosureMarker from '$lib/components/shared/DisclosureMarker.svelte';
	import { summarizeCapability, openDetail } from './capabilitySummary';
	import { fixAction } from './capabilityFix';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import { resolveAppPath } from '$lib/resolveHref';
	import { parseJobsDetail } from './capabilityJobs';
	import { localiseUtc } from './capabilityTime';
	import DbCostStatement from './DbCostStatement.svelte';
	import ScopedWorkTable from './ScopedWorkTable.svelte';
	import SettingsSection from './SettingsSection.svelte';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import type { CapabilityRow } from '$lib/api/capabilities';

	interface Props {
		capabilities: CapabilityRow[];
	}

	const { capabilities }: Props = $props();

	/** The summary line names one action; the long explanation stays in the opened detail. */
	function shortFix(fix: string): string {
		const first = fix.split(/\.\s|;\s/)[0] ?? fix;
		return first
			.replace(/\s+by hand/, '')
			.replace(/\s+in \/(?:\S+\/)*([\w-]+)/, ' in $1')
			.replace(/\s+(to see the failure|for the full report)\.?$/, '')
			.replace(/\.$/, '');
	}

	// Active rows carry no mark: only the rows that differ say so.
	let open = $state<Record<string, boolean>>({});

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

<SettingsSection
	title="Capability status"
	id="capability-status"
	testId="capability-panel"
	help="What each subsystem is doing now. Rows without a mark are working; inert means a feature reports enabled but does nothing, usually a missing credential or empty config."
>
	{#each capabilities as row (row.id)}
		{@const configPage = CONFIG_PAGE[row.id]}
		{@const summary = summarizeCapability(row.id, row.detail, row.work)}
		{@const isJobs = row.id === 'scheduled_jobs'}
		{@const action = fixAction(row.id)}
		{@const failing = isJobs
			? parseJobsDetail(row.detail, row.fix).filter((job) => job.status === 'failing')
			: []}
		{@const showFix = row.state !== 'active' && row.fix !== '' && (!isJobs || failing.length > 0)}
		{@const howTo = showFix && action !== null && action.howTo !== false}
		{@const expandable = summary !== null || howTo}
		{@const isLease = row.id === 'llm_worker_lease'}
		{@const detail = localiseUtc(row.detail)}
		<div
			class="cap-row"
			data-testid="capability-row"
			data-capability={row.id}
			data-state={row.state}
		>
			<div class="cap-row-inner">
				<div class="cap-body">
					{#snippet headline()}
						<span class="cap-label">{row.label}</span>
						{#if row.state !== 'active'}
							{@const mark = MARK[row.state]}
							<StatusMark icon={mark.icon} tone={mark.tone} label={mark.label} />
						{/if}
						<span class="cap-summary">{summary ?? detail}</span>
					{/snippet}
					{#if expandable}
						<button
							type="button"
							class="cap-head cap-head--toggle"
							aria-expanded={open[row.id] === true}
							onclick={() => (open[row.id] = !open[row.id])}
						>
							<DisclosureMarker open={open[row.id] === true} size={12} />
							{@render headline()}
						</button>
					{:else}
						<div class="cap-head">{@render headline()}</div>
					{/if}
					{#if showFix}
						<p class="cap-fix">
							<span class="cap-fix-lead">Fix:</span>
							{#if action === null}
								<MarkdownText text={shortFix(row.fix)} />
							{:else if action.href !== null}
								<a class="cap-fix-link" href={resolveAppPath(action.href)}>{action.label}</a>
							{:else}
								<button
									type="button"
									class="cap-fix-link cap-fix-button"
									aria-expanded={open[row.id] === true}
									onclick={() => (open[row.id] = !open[row.id])}
								>
									{action.label}
								</button>
							{/if}
						</p>
					{/if}
					{#if expandable && open[row.id]}
						{#if isJobs || isLease}
							<CapabilityJobRows
								kind={isJobs ? 'jobs' : 'lease'}
								detail={row.detail}
								fix={row.fix}
							/>
						{:else if row.work}
							<ScopedWorkTable work={row.work} />
						{:else if summary !== null && row.id !== 'db_cost'}
							<p class="cap-detail">{localiseUtc(openDetail(row.id, row.detail))}</p>
						{/if}
						{#if howTo}
							{#if row.id === 'db_cost'}
								<DbCostStatement detail={row.detail} />
							{:else}
								<div class="cap-detail cap-howto">
									<MarkdownText text={localiseUtc(action?.howToText ?? row.fix)} />
								</div>
							{/if}
						{/if}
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
		padding: 8px 16px;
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

	.cap-head {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		column-gap: var(--space-2);
		row-gap: 2px;
		width: 100%;
		padding: 0;
		border: 0;
		background: transparent;
		text-align: left;
	}
	.cap-head--toggle {
		cursor: pointer;
	}
	.cap-head--toggle:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.cap-summary {
		flex: 1 1 14rem;
		min-width: 0;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-2);
		line-height: 1.5;
		overflow-wrap: anywhere;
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
	.cap-fix-link {
		color: inherit;
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.cap-fix-button {
		padding: 0;
		border: 0;
		background: transparent;
		font: inherit;
		cursor: pointer;
	}
	.cap-fix-link:hover {
		color: var(--interactive-active-fg);
	}
	.cap-fix-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	.cap-fix :global(.md-root),
	.cap-fix :global(.md-p) {
		display: inline;
		font-family: inherit;
		color: inherit;
		white-space: normal;
	}
	.cap-howto :global(.md-root) {
		font-family: inherit;
		color: inherit;
	}
	.cap-howto :global(.md-p) {
		white-space: normal;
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
