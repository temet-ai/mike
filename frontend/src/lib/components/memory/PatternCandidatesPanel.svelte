<script lang="ts">
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';
	import { onMount } from 'svelte';
	import {
		dismissCandidate,
		listCandidates,
		medoidText,
		nameCandidate,
		validSlug
	} from '$lib/api/semantic';
	import type { CandidateEntry } from '$lib/api/semantic';
	import { Button } from '$lib/components/ui/button';
	import * as Field from '$lib/components/ui/field';
	import PartPlaceholder from '$lib/components/improvement/PartPlaceholder.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import MemorySection from './MemorySection.svelte';
	import { CANDIDATES_PER_PAGE, readListPage } from './listPages';

	/** `null` until the first answer. */
	let entries = $state<CandidateEntry[] | null>(null);
	let total = $state(0);
	let page = $state(1);
	let loadError = $state<string | null>(null);
	let expanded = $state<Record<number, boolean>>({});
	let slug = $state<Record<number, string>>({});
	let description = $state<Record<number, string>>({});
	let note = $state<Record<number, string>>({});
	let rowError = $state<Record<number, string | null>>({});
	let savingId = $state<number | null>(null);

	async function show(next: number): Promise<void> {
		const read = await readListPage(
			async (slice) => {
				const answer = await listCandidates('open', slice);
				return { items: answer.candidates, total: answer.total };
			},
			next,
			CANDIDATES_PER_PAGE
		);
		entries = read.items;
		total = read.total;
		page = read.page;
	}

	async function load(): Promise<void> {
		loadError = null;
		try {
			await show(page);
		} catch (e) {
			loadError = e instanceof Error ? e.message : String(e);
		}
	}

	async function decide(id: number, save: () => Promise<unknown>): Promise<void> {
		savingId = id;
		try {
			await save();
			rowError[id] = null;
			await load();
		} catch (e) {
			rowError[id] = e instanceof Error ? e.message : String(e);
		} finally {
			savingId = null;
		}
	}

	function name(event: SubmitEvent, id: number): void {
		event.preventDefault();
		const pattern = slug[id] ?? '';
		const meaning = (description[id] ?? '').trim();
		if (!validSlug(pattern) || !meaning) {
			rowError[id] = 'A name is 3 to 64 lowercase letters, digits or dashes, with a description.';
			return;
		}
		void decide(id, () => nameCandidate(id, pattern, meaning));
	}

	function dismiss(event: SubmitEvent, id: number): void {
		event.preventDefault();
		void decide(id, () => dismissCandidate(id, note[id] ?? ''));
	}

	onMount(() => {
		void load();
	});
</script>

<MemorySection
	title="Possible new failure patterns"
	{total}
	{page}
	perPage={CANDIDATES_PER_PAGE}
	onPage={show}
	testId="pattern-candidates"
>
	{#if loadError}
		<LoadErrorBanner
			title="Could not load the possible patterns."
			detail={loadError}
			onRetry={load}
		/>
	{:else if entries === null}
		<PartPlaceholder label="Loading possible patterns…" />
	{:else if entries.length === 0}
		<p class="text-sm text-[var(--text-2)]">No open candidates.</p>
	{:else}
		{#each entries as entry (entry.candidate.id)}
			{@const c = entry.candidate}
			<article
				class="flex flex-col gap-3 border border-[var(--border-subtle)] p-3"
				data-candidate-id={c.id}
			>
				<p class="text-xs text-[var(--text-3)]">
					{c.member_count} corrections in {c.session_count} sessions, {c.window_start.split('T')[0]} to
					{c.window_end.split('T')[0]}
				</p>
				<div class="text-sm"><MarkdownText text={medoidText(entry)} /></div>
				<Button
					variant="outline"
					size="sm"
					class="self-start aria-expanded:bg-[var(--interactive-active-bg)] aria-expanded:text-[var(--interactive-active-fg)]"
					aria-expanded={expanded[c.id] ?? false}
					onclick={() => (expanded[c.id] = !(expanded[c.id] ?? false))}
				>
					Every member
				</Button>
				{#if expanded[c.id]}
					<ol class="flex flex-col gap-3">
						{#each entry.members as m (m.item_id)}
							<li
								class="border-t border-[var(--border-subtle)] pt-3 text-xs text-[var(--text-2)]"
								data-member-id={m.item_id}
							>
								{#if m.status === 'gone'}
									item {m.item_id} is gone
								{:else}
									<MarkdownText text={m.text ?? ''} />
								{/if}
							</li>
						{/each}
					</ol>
				{/if}
				<div class="pc-decide">
					<form class="pc-form pc-form--name" onsubmit={(event) => name(event, c.id)}>
						<Field.Root
							class="pc-slug"
							placeholder="pattern-name"
							aria-label={`Pattern name for candidate ${c.id}`}
							bind:value={() => slug[c.id] ?? '', (typed) => (slug[c.id] = typed ?? '')}
						/>
						<Field.Root
							class="pc-text"
							placeholder="What the pattern is"
							aria-label={`Description for candidate ${c.id}`}
							bind:value={
								() => description[c.id] ?? '', (typed) => (description[c.id] = typed ?? '')
							}
						/>
						<Button type="submit" disabled={savingId === c.id}>Name</Button>
					</form>
					<form class="pc-form" onsubmit={(event) => dismiss(event, c.id)}>
						<Field.Root
							class="pc-text"
							placeholder="Why not"
							aria-label={`Dismissal note for candidate ${c.id}`}
							bind:value={() => note[c.id] ?? '', (typed) => (note[c.id] = typed ?? '')}
						/>
						<Button type="submit" variant="outline" disabled={savingId === c.id}>Dismiss</Button>
					</form>
				</div>
				{#if rowError[c.id]}
					<p class="text-xs text-[var(--status-danger-fg)]" role="alert">{rowError[c.id]}</p>
				{/if}
			</article>
		{/each}
	{/if}
</MemorySection>

<style>
	.pc-decide {
		display: flex;
		flex-wrap: wrap;
		gap: var(--space-2) var(--space-5);
	}
	.pc-form {
		display: flex;
		flex: 2 1 16rem;
		flex-wrap: wrap;
		align-items: center;
		gap: var(--space-2);
	}
	.pc-form--name {
		flex: 3 1 28rem;
	}
	.pc-form :global(.pc-slug) {
		flex: 1 1 9rem;
	}
	.pc-form :global(.pc-text) {
		flex: 2 1 10rem;
	}
</style>
