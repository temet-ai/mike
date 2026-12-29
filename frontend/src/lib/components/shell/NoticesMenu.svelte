<script lang="ts">
	import { onMount } from 'svelte';
	import { Bell, Info, TriangleAlert } from '@lucide/svelte';
	import { getMikeState, type Fact, type MikeState } from '$lib/api/state';
	import { alertAction } from '$lib/components/home/alertActions';
	import { localiseUtc } from '$lib/components/settings/capabilityTime';
	import * as Popover from '$lib/components/ui/popover';
	import { StatusMark } from '$lib/components/ui/status-mark';
	import { resolveAppPath } from '$lib/resolveHref';
	import { formatSastStamp } from '$lib/time';
	import { noticeKey, noticeLists, type NoticeLists, noticeWords } from './notices';

	interface Props {
		/** Reads what is wrong now. Stories pass fixtures; the top bar uses the inspect API. */
		load?: () => Promise<Pick<MikeState, 'alerts' | 'notices'>>;
		pollMs?: number;
	}

	const { load = getMikeState, pollMs = 60_000 }: Props = $props();

	let open = $state(false);
	let latest: NoticeLists | null = null;
	/** Null until the first answer. An open list stays as it is and catches up when it closes. */
	let shown = $state.raw<NoticeLists | null>(null);
	let readAt = $state<string | null>(null);
	let failed = $state(false);
	let triedAt = 0;
	let reading = false;

	const count = $derived(shown === null ? null : shown.alerts.length + shown.notices.length);
	const countText = $derived(count === null ? '—' : count > 99 ? '99+' : String(count));
	const readText = $derived.by(() => {
		if (readAt === null) return failed ? 'Could not be read yet' : 'Not read yet';
		const last = `Last read at ${formatSastStamp(readAt)}`;
		return failed ? `Could not be read. ${last}` : last;
	});

	async function read(): Promise<void> {
		if (reading) return;
		reading = true;
		triedAt = Date.now();
		try {
			latest = noticeLists(await load());
			readAt = new Date().toISOString();
			failed = false;
			if (!open || shown === null) shown = latest;
		} catch {
			failed = true;
		} finally {
			reading = false;
		}
	}

	function setOpen(next: boolean): void {
		open = next;
		if (!next) shown = latest;
	}

	onMount(() => {
		const visible = () => document.visibilityState === 'visible';
		const seen = () => {
			if (visible() && Date.now() - triedAt >= pollMs) void read();
		};
		void read();
		const poll = setInterval(() => {
			if (visible()) void read();
		}, pollMs);
		document.addEventListener('visibilitychange', seen);
		return () => {
			clearInterval(poll);
			document.removeEventListener('visibilitychange', seen);
		};
	});
</script>

{#snippet list(facts: Fact[], alert: boolean)}
	<ul class="nm-list">
		{#each facts as fact (noticeKey(fact))}
			{@const action = alertAction(fact)}
			<li class="nm-item" data-slot="notice" data-notice={fact.id}>
				<div class="nm-head">
					<StatusMark
						icon={alert ? TriangleAlert : Info}
						tone={alert ? 'warning' : 'strong'}
						label={fact.label}
					/>
					<a class="nm-link" href={resolveAppPath(action.href)} onclick={() => setOpen(false)}>
						{action.label}
					</a>
				</div>
				<p class="nm-detail">{localiseUtc(noticeWords(fact))}</p>
			</li>
		{/each}
	</ul>
{/snippet}

<Popover.Root bind:open={() => open, setOpen}>
	<Popover.Trigger>
		{#snippet child({ props })}
			<button
				{...props}
				type="button"
				class="mini-btn nm-trigger"
				aria-label="Notices: {count ?? 'not read yet'}"
				data-slot="notices-trigger"
			>
				<Bell class="size-3" aria-hidden="true" />
				<span class="nm-word">Notices</span>
				<span
					class="nm-count"
					data-slot="notices-count"
					data-tone={shown?.alerts.length ? 'alert' : count ? 'some' : 'none'}
				>
					{countText}
				</span>
			</button>
		{/snippet}
	</Popover.Trigger>
	<Popover.Content align="end" class="w-[34rem]" role="dialog" aria-label="Notices">
		<div class="nm-top">
			<h2 class="panel-subhd nm-title">Notices</h2>
			<p class="nm-read" class:nm-read--failed={failed} role="status" data-slot="notices-read">
				{readText}
			</p>
		</div>
		{#if shown !== null && count === 0}
			<p class="nm-none">No notices.</p>
		{:else if shown !== null}
			{#if shown.alerts.length > 0}
				<h3 class="panel-subhd nm-group">Affects sessions</h3>
				{@render list(shown.alerts, true)}
			{/if}
			{#if shown.notices.length > 0}
				{#if shown.alerts.length > 0}
					<h3 class="panel-subhd nm-group">Does not affect sessions</h3>
				{/if}
				{@render list(shown.notices, false)}
			{/if}
		{/if}
	</Popover.Content>
</Popover.Root>

<style>
	.nm-trigger[aria-expanded='true'] {
		color: var(--interactive-active-fg);
		border-color: var(--interactive-active-border);
	}
	/* Holds "99+", so a changing count moves nothing in the bar. */
	.nm-count {
		min-inline-size: 3ch;
		text-align: center;
		font-variant-numeric: tabular-nums;
		color: var(--text-3);
	}
	.nm-count[data-tone='some'] {
		color: var(--text-strong);
	}
	.nm-count[data-tone='alert'] {
		color: var(--status-warning-fg);
	}
	.nm-top {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		justify-content: space-between;
		gap: var(--space-1) var(--space-4);
		padding-bottom: var(--space-2);
		border-bottom: var(--hairline) solid var(--border-default);
	}
	.nm-title,
	.nm-group,
	.nm-read,
	.nm-none,
	.nm-detail {
		margin: 0;
	}
	.nm-title {
		color: var(--text-1);
	}
	.nm-read {
		color: var(--text-3);
		font-size: var(--text-xs);
		font-variant-numeric: tabular-nums;
	}
	.nm-read--failed {
		color: var(--status-warning-fg);
	}
	.nm-none {
		padding-top: var(--space-3);
		color: var(--text-1);
		font-size: var(--text-sm);
	}
	.nm-group {
		padding-top: var(--space-3);
	}
	.nm-list {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	.nm-item {
		padding: var(--space-3) 0;
	}
	.nm-item + .nm-item {
		border-top: var(--hairline) solid var(--border-subtle);
	}
	.nm-item:last-child {
		padding-bottom: var(--space-1);
	}
	.nm-head {
		display: flex;
		align-items: center;
		justify-content: space-between;
		gap: var(--space-4);
	}
	.nm-link {
		flex-shrink: 0;
		color: var(--text-1);
		font-size: var(--text-sm);
		line-height: var(--leading-tight);
		text-decoration: underline;
		text-underline-offset: 3px;
	}
	.nm-link:hover {
		color: var(--text-strong);
	}
	.nm-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
	/* Under the label, past the icon and its gap. */
	.nm-detail {
		padding-inline-start: calc(12px + var(--space-1));
		margin-top: var(--space-1);
		color: var(--text-2);
		font-size: var(--text-sm);
		line-height: var(--leading-body);
	}
	/* On a phone the top bar's buttons are icons; the name stays in the label. */
	@media (max-width: 47.999rem) {
		.nm-word {
			display: none;
		}
	}
</style>
