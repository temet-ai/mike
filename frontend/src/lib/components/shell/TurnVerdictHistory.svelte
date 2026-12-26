<script lang="ts">
	import { getTurnVerdicts, type TurnVerdictsPage } from '$lib/api/turnVerdicts';
	import { WITHHELD } from '$lib/components/eval/evalReview';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import { formatClockLabel } from '$lib/time';

	let { turnId }: { turnId: number } = $props();

	type State =
		| { kind: 'loading' }
		| { kind: 'error'; message: string }
		| { kind: 'ready'; page: TurnVerdictsPage };
	let state = $state<State>({ kind: 'loading' });

	$effect(() => {
		const id = turnId;
		state = { kind: 'loading' };
		getTurnVerdicts(id).then(
			(page) => (state = { kind: 'ready', page }),
			(err: unknown) =>
				(state = { kind: 'error', message: err instanceof Error ? err.message : String(err) })
		);
	});

	const words = (value: string | null): string => (value ?? '').replaceAll('_', ' ');
</script>

<div class="flex max-h-[60vh] flex-col gap-2 overflow-y-auto" data-slot="turn-verdict-history">
	<h4 class="m-0 text-xs font-semibold uppercase tracking-kpi text-[var(--text-3)]">
		Verdict history
	</h4>
	{#if state.kind === 'loading'}
		<p class="m-0 text-label text-[var(--text-3)]">Loading verdicts</p>
	{:else if state.kind === 'error'}
		<LoadErrorBanner title="Couldn't load verdicts" detail={state.message} />
	{:else if state.page.verdicts.length === 0}
		<p class="m-0 text-label text-[var(--text-3)]">No verdict has been written for this turn.</p>
	{:else}
		<ol class="m-0 flex list-none flex-col gap-3 p-0">
			{#each state.page.verdicts as verdict (verdict.id)}
				<li
					class="flex flex-col gap-1 border-t border-[var(--border-subtle)] pt-2 first:border-t-0 first:pt-0"
				>
					<div
						class="flex flex-wrap items-baseline gap-x-2 font-mono text-micro text-[var(--text-3)]"
					>
						<time datetime={verdict.created_at}>
							{formatClockLabel(verdict.created_at, Date.now())}
						</time>
						<span>{verdict.source}</span>
						<span>{verdict.model}</span>
						{#if verdict.is_live_projection}<span class="text-[var(--text-1)]">current</span>{/if}
					</div>
					<div class="text-sm font-semibold text-[var(--text-strong)]">
						{[words(verdict.reaction), words(verdict.delivery), words(verdict.legacy_label)]
							.filter((part) => part.length > 0)
							.join(' · ') || 'no label'}
						<span class="font-mono text-micro font-normal text-[var(--text-3)]">
							{Math.round(verdict.confidence * 100)}%
						</span>
					</div>
					{#if verdict.input_is_left_out && !verdict.rationale}
						<p class="m-0 text-label text-[var(--text-2)]">{WITHHELD.verdict}</p>
					{/if}
					{#if verdict.rationale}
						<p class="m-0 whitespace-pre-wrap text-label text-[var(--text-2)]">
							{verdict.rationale}
						</p>
					{/if}
					{#if verdict.unmet_ask}
						<p class="m-0 whitespace-pre-wrap text-label text-[var(--text-2)]">
							Unmet ask: {verdict.unmet_ask}
						</p>
					{/if}
				</li>
			{/each}
		</ol>
	{/if}
</div>
