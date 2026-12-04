<script lang="ts">
	import { onMount } from 'svelte';
	import { getDbCostStatement } from '$lib/api/capabilities';
	import CopyIconButton from '$lib/components/shared/CopyIconButton.svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';

	interface Props {
		/** The row's detail text, which names the worst statement as `statement <queryid>`. */
		detail: string;
	}

	const { detail }: Props = $props();

	const FACTS =
		/statement (-?\d+) ran (\d+) times at ([\d.]+) ms mean \(.*?budget ([\d.]+) ms, [\d.]+ calls\/s\) for (\d+) DB-seconds per hour/;
	/** The worst statement's numbers on one line: id, calls, mean, budget and DB time per hour. */
	const facts = $derived.by(() => {
		const m = FACTS.exec(detail);
		return m
			? `statement ${m[1]} · ${m[2]} calls · ${m[3]} ms mean · budget ${m[4]} ms · ${m[5]} DB-s/h`
			: null;
	});

	const queryId = $derived(/statement (-?\d+)/.exec(detail)?.[1] ?? null);
	let sql = $state<string | null>(null);
	let failed = $state<string | null>(null);

	onMount(() => {
		if (queryId === null) return;
		getDbCostStatement(queryId)
			.then((text) => {
				sql = text;
			})
			.catch((e: unknown) => {
				failed = e instanceof Error ? e.message : String(e);
			});
	});
</script>

<div class="dbs" data-slot="db-cost-statement">
	{#if facts !== null}<p class="dbs-facts">{facts}</p>{/if}
	<p class="dbs-fix">
		<span class="dbs-lead">Fix:</span>
		<MarkdownText
			text="run EXPLAIN (ANALYZE, BUFFERS, IO) on it; the budgets are `[db_cost]` in config.toml."
		/>
	</p>
	{#if sql !== null}
		<div class="dbs-head">
			<span class="dbs-label">Worst statement</span>
			<CopyIconButton getText={() => sql} label="Copy SQL" />
		</div>
		<div class="dbs-body">
			<MarkdownText text={'```\n' + sql + '\n```'} />
		</div>
	{:else if failed !== null}
		<p class="dbs-note" role="alert">Could not load the statement: {failed}</p>
	{/if}
</div>

<style>
	.dbs {
		display: flex;
		flex-direction: column;
		gap: var(--space-1);
		min-width: 0;
	}
	.dbs-facts,
	.dbs-fix {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--text-2);
		overflow-wrap: anywhere;
	}
	.dbs-fix {
		display: flex;
		gap: var(--space-1);
		color: var(--status-warning-fg);
	}
	.dbs-lead {
		font-weight: 600;
	}
	.dbs-head {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
	.dbs-label {
		font-size: var(--text-xs);
		color: var(--text-3);
	}
	.dbs-body {
		max-height: 14rem;
		overflow: auto;
		font-size: var(--text-xs);
	}
	.dbs-note {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--status-danger-fg);
	}
</style>
