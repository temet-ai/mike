<!--
@component
The pairs of topics that may be the same: those that wait for an answer, those that were merged and
those kept apart. The page reads the pairs and keeps the open view in its address; the answers and
the lessons of a pair are handled here. An answered pair stays where it is until a view is chosen.
-->
<script lang="ts">
	import { untrack } from 'svelte';
	import { SvelteMap } from 'svelte/reactivity';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import PartPlaceholder from '$lib/components/improvement/PartPlaceholder.svelte';
	import { CountFilter } from '$lib/components/ui/count-filter';
	import type { TopicMerge } from '$lib/api/lessonFiling';
	import MemorySection from './MemorySection.svelte';
	import TopicMergeRow from './TopicMergeRow.svelte';
	import { TOPIC_MERGES_PER_PAGE } from './listPages';
	import {
		EMPTY_VIEW,
		cutOffLine,
		latestRows,
		rowsOfView,
		topicMergeViewOf,
		type TopicMergeView
	} from './topicMergeWords';

	interface Props {
		/** The pairs of all four statuses in one list; null while they are read and when that failed. */
		merges: readonly TopicMerge[] | null;
		/** Why the pairs could not be read. */
		failure?: string | null;
		onRetry: () => void;
		view: TopicMergeView;
		onView: (view: TopicMergeView) => void;
	}

	const { merges, failure = null, onRetry, view, onView }: Props = $props();

	const answered = new SvelteMap<number, TopicMerge>();
	let said = $state({ times: 0, sentence: '' });

	const rows = $derived(latestRows(merges ?? [], answered.values()));
	const views = $derived([
		{ value: 'waiting', label: 'Waiting', count: rowsOfView(rows, 'waiting').length },
		{ value: 'merged', label: 'Merged', count: rowsOfView(rows, 'merged').length },
		{ value: 'apart', label: 'Apart', count: rowsOfView(rows, 'apart').length }
	]);

	/** Fixed when a view is opened or the pairs are read again, so an answer moves no pair. */
	const listed = $derived.by(() => {
		const read = merges ?? [];
		const open = view;
		return untrack(() => rowsOfView(latestRows(read, answered.values()), open).map((r) => r.id));
	});
	let page = $derived.by(() => {
		void listed;
		return 1;
	});
	const shown = $derived.by(() => {
		const start = (page - 1) * TOPIC_MERGES_PER_PAGE;
		const byId = new Map(rows.map((row) => [row.id, row]));
		return listed
			.slice(start, start + TOPIC_MERGES_PER_PAGE)
			.map((id) => byId.get(id))
			.filter((row) => row !== undefined);
	});
	const cutOff = $derived(cutOffLine(merges ?? [], view));

	function keep(merge: TopicMerge, sentence: string): void {
		answered.set(merge.id, merge);
		said = { times: said.times + 1, sentence };
	}
</script>

<MemorySection
	title="Topics that may be the same"
	hint="Undoing a merge moves its lessons back. mike does not merge or suggest a pair again once you have said they differ."
	total={merges === null ? 0 : listed.length}
	showTotal={false}
	{page}
	perPage={TOPIC_MERGES_PER_PAGE}
	onPage={(next) => {
		page = next;
	}}
	testId="topic-merges"
>
	<!-- A new element each time, so that the same sentence about a second pair is announced as well. -->
	<div class="sr-only" role="status">
		{#key said.times}<span>{said.sentence}</span>{/key}
	</div>
	{#if merges !== null}
		<p class="tms-lead">
			mike merges two topics by itself when it is sure enough, and asks about the rest. Open a pair
			to read the lessons of both.
		</p>
		<CountFilter
			aria-label="Which pairs to show"
			items={views}
			value={view}
			onValueChange={(next) => onView(topicMergeViewOf(next))}
		/>
		{#if shown.length === 0}
			<p class="tms-lead">{EMPTY_VIEW[view]}</p>
		{:else}
			{#key view}
				<ul class="edge mech-group tms-list" role="list">
					{#each shown as merge (merge.id)}
						<li><TopicMergeRow {merge} onAnswered={keep} /></li>
					{/each}
				</ul>
			{/key}
			{#if cutOff !== null}
				<p class="tms-cut">{cutOff}</p>
			{/if}
		{/if}
	{:else if failure !== null}
		<LoadErrorBanner title="Could not load the topics" detail={failure} {onRetry} />
	{:else}
		<PartPlaceholder label="Loading topics…" />
	{/if}
</MemorySection>

<style>
	.tms-lead {
		margin: 0;
		font-size: var(--text-sm);
		line-height: var(--leading-body);
		color: var(--text-2);
	}
	.tms-list {
		margin: 0;
		list-style: none;
	}
	.tms-cut {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--text-3);
	}
</style>
