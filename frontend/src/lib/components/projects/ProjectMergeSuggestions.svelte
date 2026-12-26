<script module lang="ts">
	import type { ProjectMergeSuggestion } from '$lib/api';

	export function pairKey(suggestion: ProjectMergeSuggestion): string {
		return `${suggestion.source_path}\n${suggestion.target_uuid}`;
	}
</script>

<script lang="ts">
	import { tick } from 'svelte';
	import { Copy } from '@lucide/svelte';
	import { Button } from '$lib/components/ui/button';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import ProjectHeldPairs from './ProjectHeldPairs.svelte';
	import { projectNames } from '$lib/projectNames.svelte';

	interface Props {
		suggestions: readonly ProjectMergeSuggestion[];
		onMerge: (suggestion: ProjectMergeSuggestion) => void;
		onDifferent: (suggestion: ProjectMergeSuggestion) => void | Promise<void>;
		errors?: ReadonlyMap<string, string>;
		/** Pairs kept back for a blind check; see `ProjectHeldPairs`. */
		held?: { count: number; shown: boolean; onShow: () => Promise<string | null> };
	}

	const { suggestions, onMerge, onDifferent, errors, held }: Props = $props();

	const tellsOfHeld = $derived(held !== undefined && (held.count > 0 || held.shown));

	let list = $state<HTMLUListElement>();

	async function callDifferent(suggestion: ProjectMergeSuggestion): Promise<void> {
		const at = suggestions.findIndex((s) => pairKey(s) === pairKey(suggestion));
		await onDifferent(suggestion);
		await tick();
		if (document.activeElement !== document.body) return;
		const left = list?.querySelectorAll<HTMLElement>(
			'[data-slot="project-merge-suggestion-different"]'
		);
		left?.[Math.min(at, left.length - 1)]?.focus();
	}

	function place(path: string): string {
		return projectNames.place(path) ?? projectNames.name(path);
	}

	function reason(suggestion: ProjectMergeSuggestion): string {
		return (
			suggestion.because ?? `${Math.round(suggestion.probability * 100)}% likely the same project`
		);
	}
</script>

{#if suggestions.length > 0 || tellsOfHeld}
	<div data-slot="project-merge-suggestions">
		<SectionCard
			title="Possible duplicates"
			titleIcon={Copy}
			titleTooltip="Projects that look like the same folder or copies of one another. Nothing merges until you confirm. A pair you call different isn't suggested again."
		>
			{#if suggestions.length > 0}
				<ul class="pms-list" bind:this={list}>
					{#each suggestions as suggestion (pairKey(suggestion))}
						{@const error = errors?.get(pairKey(suggestion))}
						<li
							class="pms-row"
							data-slot="project-merge-suggestion"
							data-failed={error ? '' : undefined}
						>
							<div class="pms-pair">
								<span class="pms-path" data-slot="project-merge-suggestion-source">
									{place(suggestion.source_path)}
								</span>
								<span class="pms-path pms-path--target" data-slot="project-merge-suggestion-target">
									{place(suggestion.target_path)}
								</span>
								{#if error}
									<p class="pms-error" role="alert">The choice was not saved: {error}</p>
								{/if}
							</div>
							<span class="pms-reason" data-slot="project-merge-suggestion-reason">
								{reason(suggestion)}
							</span>
							<div class="pms-actions">
								<Button
									variant="ghost"
									onclick={() => onMerge(suggestion)}
									aria-label={`Merge ${place(suggestion.source_path)} into ${place(suggestion.target_path)}`}
									data-slot="project-merge-suggestion-merge"
								>
									Merge
								</Button>
								<Button
									variant="ghost"
									onclick={() => void callDifferent(suggestion)}
									aria-label={`${place(suggestion.source_path)} and ${place(suggestion.target_path)} are different projects`}
									data-slot="project-merge-suggestion-different"
								>
									Different projects
								</Button>
							</div>
						</li>
					{/each}
				</ul>
			{/if}
			{#if held && tellsOfHeld}
				<div class:pms-held={suggestions.length > 0}>
					<ProjectHeldPairs {...held} listed={suggestions.length} />
				</div>
			{/if}
		</SectionCard>
	</div>
{/if}

<style>
	.pms-list {
		display: flex;
		flex-direction: column;
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.pms-row {
		display: flex;
		align-items: center;
		gap: var(--space-3);
		padding: var(--space-2) 0;
	}
	.pms-row + .pms-row {
		border-top: 1px solid var(--border-subtle);
	}
	.pms-held {
		border-top: 1px solid var(--border-subtle);
	}
	.pms-pair {
		display: flex;
		min-width: 0;
		flex: 1 1 0;
		flex-direction: column;
		gap: var(--space-1);
	}
	.pms-path {
		font-family: var(--font-mono);
		font-size: var(--text-sm);
		color: var(--text-1);
		overflow-wrap: anywhere;
	}
	.pms-path--target {
		color: var(--text-2);
	}
	.pms-error {
		margin: 0;
		font-size: var(--text-sm);
		color: var(--status-danger-fg);
	}
	.pms-reason {
		flex: 0 1 auto;
		min-width: 0;
		max-width: 24rem;
		font-size: var(--text-sm);
		color: var(--text-2);
		overflow-wrap: anywhere;
		text-align: right;
	}
	.pms-actions {
		display: flex;
		flex: none;
		gap: var(--space-1);
	}
	.pms-row:not(:hover, :focus-within, [data-failed]) .pms-actions {
		opacity: 0;
	}
</style>
