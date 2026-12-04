<script lang="ts">
	import type { Snippet } from 'svelte';
	import { RefreshCw, CircleCheck, CircleX } from '@lucide/svelte';
	import { getLaunchDoctor, LaunchApiError } from '$lib/api/launches';
	import type { DoctorReport } from '$lib/api/launches';
	import SettingsSection from './SettingsSection.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import { Button } from '$lib/components/ui/button';

	/** The Launcher section: its settings, with Validate in the header and the result above them. */
	interface Props {
		backend: string;
		title?: string;
		id?: string;
		level?: 'h2' | 'h3';
		children: Snippet;
	}

	const { backend, title = 'Launcher', id = 'launcher', level = 'h3', children }: Props = $props();

	let validating = $state(false);
	let report = $state<DoctorReport | null>(null);
	let error = $state<string | null>(null);

	async function runValidate(): Promise<void> {
		validating = true;
		error = null;
		try {
			report = await getLaunchDoctor();
		} catch (err) {
			error = err instanceof LaunchApiError ? err.message : String(err);
		} finally {
			validating = false;
		}
	}
</script>

<SettingsSection
	{title}
	{id}
	{level}
	help="Validate opens and closes a real scratch terminal surface on the chosen backend, so it takes a few seconds."
>
	{#snippet action()}
		<Button variant="outline" size="sm" disabled={validating} onclick={() => void runValidate()}>
			<RefreshCw size={13} aria-hidden="true" class={validating ? 'lbv-spin' : undefined} />
			{validating ? 'Validating...' : 'Validate'}
		</Button>
	{/snippet}

	{#if error || validating || report}
		<div class="lbv-body">
			{#if report && report.backend !== backend}
				<p class="lbv-mismatch" role="status">
					Running backend: <code>{report.backend}</code> (set by <code>MIKE_LAUNCH_BACKEND</code> or
					a flag). The setting <code>{backend}</code> applies after a restart.
				</p>
			{/if}

			{#if error}
				<p class="lbv-error" role="alert">{error}</p>
			{/if}

			{#if validating}
				<p class="lbv-status" role="status" aria-live="polite">
					Validating {backend} — opening a scratch surface, running it, closing it.
				</p>
			{:else if report}
				<div class="lbv-report">
					<span
						class="lbv-report__verdict"
						class:lbv-report__verdict--pass={report.passed}
						class:lbv-report__verdict--fail={!report.passed}
					>
						{#if report.passed}
							<CircleCheck size={14} aria-hidden="true" />
							<span>All checks passed</span>
						{:else}
							<CircleX size={14} aria-hidden="true" />
							<span>One or more checks failed</span>
						{/if}
					</span>
					<ul class="lbv-checks" role="list">
						{#each report.checks as check (check.name)}
							<li class="lbv-check" data-passed={check.passed}>
								<span
									class="lbv-check__icon"
									class:lbv-check__icon--pass={check.passed}
									class:lbv-check__icon--fail={!check.passed}
								>
									{#if check.passed}
										<CircleCheck size={13} aria-hidden="true" />
									{:else}
										<CircleX size={13} aria-hidden="true" />
									{/if}
								</span>
								<div class="lbv-check__body">
									<span class="lbv-check__name">{check.name}</span>
									<div class="lbv-check__detail"><MarkdownText text={check.detail} /></div>
									{#if !check.passed && check.remedy}
										<div class="lbv-check__remedy">
											<span class="lbv-check__remedy-lead">Fix:</span>
											<MarkdownText text={check.remedy} />
										</div>
									{/if}
								</div>
							</li>
						{/each}
					</ul>
				</div>
			{/if}
		</div>
	{/if}
	{@render children()}
</SettingsSection>

<style>
	.lbv-body {
		display: flex;
		flex-direction: column;
		gap: 12px;
		padding: 14px 20px;
		border-bottom: 1px solid var(--border-subtle);
	}
	.lbv-status {
		margin: 0;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--status-info-fg);
	}
	.lbv-error {
		margin: 0;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--status-danger-fg);
		overflow-wrap: break-word;
		word-break: break-word;
	}
	.lbv-mismatch {
		margin: 0;
		font-size: max(12px, var(--text-floor, 0px));
		line-height: 1.5;
		color: var(--status-warning-fg);
		overflow-wrap: break-word;
		word-break: break-word;
	}
	.lbv-mismatch code {
		font-family: var(--font-mono, monospace);
	}

	:global(.lbv-spin) {
		animation: lbv-spin 0.9s linear infinite;
	}
	@keyframes lbv-spin {
		from {
			transform: rotate(0deg);
		}
		to {
			transform: rotate(360deg);
		}
	}

	.lbv-report {
		display: flex;
		flex-direction: column;
		gap: 10px;
	}
	.lbv-report__verdict {
		display: inline-flex;
		align-items: center;
		gap: 6px;
		align-self: flex-start;
		font-size: max(12px, var(--text-floor, 0px));
		font-weight: 600;
	}
	.lbv-report__verdict--pass {
		color: var(--status-success-fg);
	}
	.lbv-report__verdict--fail {
		color: var(--status-danger-fg);
	}

	.lbv-checks {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		border: 1px solid var(--border-subtle);
		border-radius: var(--r-tol);
		overflow: hidden;
	}
	.lbv-check {
		display: flex;
		align-items: flex-start;
		gap: 10px;
		padding: 8px 10px;
		border-bottom: 1px solid var(--border-subtle);
	}
	.lbv-check:last-child {
		border-bottom: none;
	}
	.lbv-check__icon {
		flex-shrink: 0;
		margin-top: 1px;
	}
	.lbv-check__icon--pass {
		color: var(--status-success-fg);
	}
	.lbv-check__icon--fail {
		color: var(--status-danger-fg);
	}
	.lbv-check__body {
		display: flex;
		flex-direction: column;
		gap: 2px;
		min-width: 0;
	}
	.lbv-check__name {
		font-family: var(--font-mono, monospace);
		font-size: max(12px, var(--text-floor, 0px));
		font-weight: 600;
		color: var(--text-strong);
	}
	.lbv-check__detail {
		margin: 0;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-2);
		line-height: 1.5;
		overflow-wrap: break-word;
		word-break: break-word;
	}
	.lbv-check__remedy {
		margin: 0;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--status-warning-fg);
		line-height: 1.5;
		overflow-wrap: break-word;
		word-break: break-word;
	}
	.lbv-check__detail :global(.md-root),
	.lbv-check__remedy :global(.md-root),
	.lbv-check__remedy :global(.md-p) {
		font-family: inherit;
		color: inherit;
	}
	.lbv-check__remedy :global(.md-root),
	.lbv-check__remedy :global(.md-p) {
		display: inline;
	}
	.lbv-check__remedy-lead {
		font-weight: 600;
	}
</style>
