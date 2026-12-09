<script lang="ts">
	import { getSessionVerdicts, type SessionVerdictsPage } from '$lib/api/turnVerdicts';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import { formatClockLabel } from '$lib/time';

	let { sessionId }: { sessionId: string } = $props();

	type State =
		| { kind: 'loading' }
		| { kind: 'error'; message: string }
		| { kind: 'ready'; page: SessionVerdictsPage };
	let state = $state<State>({ kind: 'loading' });

	$effect(() => {
		const id = sessionId;
		state = { kind: 'loading' };
		getSessionVerdicts(id).then(
			(page) => (state = { kind: 'ready', page }),
			(err: unknown) =>
				(state = { kind: 'error', message: err instanceof Error ? err.message : String(err) })
		);
	});
</script>

<div class="flex max-h-[60vh] flex-col gap-2 overflow-y-auto" data-slot="session-verdict-history">
	<h4 class="m-0 text-xs font-semibold uppercase tracking-kpi text-[var(--text-3)]">
		Verdict history
	</h4>
	{#if state.kind === 'loading'}
		<p class="m-0 text-label text-[var(--text-3)]">Loading verdicts</p>
	{:else if state.kind === 'error'}
		<LoadErrorBanner title="Couldn't load verdicts" detail={state.message} />
	{:else if state.page.verdicts.length === 0}
		<p class="m-0 text-label text-[var(--text-3)]">No verdict has been written for this session.</p>
	{:else}
		<ol class="m-0 flex list-none flex-col gap-3 p-0">
			{#each state.page.verdicts as verdict (verdict.id)}
				<li
					class="flex flex-col gap-1 border-t border-[var(--border-subtle)] pt-2 first:border-t-0 first:pt-0"
				>
					<div
						class="flex flex-wrap items-baseline gap-x-2 font-mono text-micro text-[var(--text-3)]"
					>
						<time datetime={verdict.judged_at}>
							{formatClockLabel(verdict.judged_at, Date.now())}
						</time>
						<span>{verdict.mode}</span>
						<span>{verdict.judge_model}</span>
						<span>rubric {verdict.rubric_version}</span>
						{#if verdict.bundle_id !== null}<span>bundle #{verdict.bundle_id}</span>{/if}
					</div>
					<div class="text-sm font-semibold text-[var(--text-strong)]">
						{verdict.outcome}
						{#if verdict.end_label}· {verdict.end_label.replaceAll('_', ' ')}{/if}
						{#if verdict.quality_score !== null}
							<span class="font-mono text-micro font-normal text-[var(--text-3)]">
								score {Math.round(verdict.quality_score * 100)}%
							</span>
						{/if}
					</div>
					{#if verdict.rationale}
						<p class="m-0 whitespace-pre-wrap text-label text-[var(--text-2)]">
							{verdict.rationale}
						</p>
					{/if}
				</li>
			{/each}
		</ol>
	{/if}
</div>
