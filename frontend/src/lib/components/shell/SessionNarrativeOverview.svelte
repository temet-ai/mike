<script lang="ts">
	import { NotebookText } from '@lucide/svelte';
	import MarkdownText from '$lib/components/shared/MarkdownText.svelte';

	interface Props {
		overview?: string;
	}

	let { overview = '' }: Props = $props();

	const hasOverview = $derived(overview.trim().length > 0);
</script>

{#if hasOverview}
	<div class="sno-card edge edge-green">
		<div class="sno-card-hd panel-hd">
			<NotebookText size={12} aria-hidden="true" />
			Session overview
		</div>
		<div class="sno-body">
			<MarkdownText class="sno-text" text={overview} />
		</div>
	</div>
{/if}

<style>
	.sno-card {
		--edge: 10px;
		display: flex;
		flex-direction: column;
		min-width: 0;
		height: 100%;
	}

	.sno-card-hd {
		display: flex;
		align-items: center;
		gap: 6px;
		padding: 10px 12px;
		border-bottom: 1px solid var(--border-subtle);
	}

	.sno-body {
		display: flex;
		flex-direction: column;
		gap: 10px;
		padding: 12px;
	}

	.sno-body :global(.sno-text) {
		margin: 0;
		max-width: 92ch;
		font-family: var(--font-mono, monospace);
		font-size: max(12px, var(--text-floor, 0px));
		line-height: 1.55;
		color: var(--text-1);
	}
</style>
