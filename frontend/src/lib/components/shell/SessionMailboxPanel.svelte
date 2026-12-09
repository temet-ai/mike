<script lang="ts">
	import { Inbox } from '@lucide/svelte';
	import { getContext, untrack } from 'svelte';
	import { resolve } from '$app/paths';
	import { getSessionThreads } from '$lib/comms/api';
	import {
		describeDelivery,
		toneBadgeClass,
		type DeliveryTone
	} from '$lib/comms/deliveryPresentation';
	import type { ThreadSummaryDto } from '$lib/comms/types';
	import { MAILBOX_STORE_KEY } from '$lib/context-keys';
	import { createSessionMailboxStore } from '$lib/stores/mailbox.svelte';
	import type { SessionMailboxStore } from '$lib/stores/mailbox.svelte';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import { formatRelative } from '$lib/time';
	import { ArrowRight } from '@lucide/svelte';

	interface Props {
		sessionId: string;
		now: number;
		grouped?: boolean;
	}

	let { sessionId, now, grouped = false }: Props = $props();

	const contextStore = getContext<SessionMailboxStore | undefined>(MAILBOX_STORE_KEY);
	const store: SessionMailboxStore = contextStore ?? createSessionMailboxStore();

	$effect(() => {
		const sid = sessionId;
		untrack(() => {
			if (!sid) return;
			void store.load(sid);
		});
	});

	const forCurrentSession = $derived(store.currentId === sessionId);
	const envelope = $derived(forCurrentSession ? store.envelope : null);
	const loading = $derived(!forCurrentSession || store.loading);
	const loaded = $derived(forCurrentSession && store.loaded);
	const error = $derived(forCurrentSession ? store.error : null);

	interface DeliveryBucket {
		label: string;
		tone: DeliveryTone;
		count: number;
	}

	const DELIVERY_LABEL_ORDER = [
		'Queued',
		'Retrying',
		'Waiting a while',
		'Delivered',
		'Read',
		'Delivery stopped'
	];

	const deliveryBuckets = $derived.by((): DeliveryBucket[] => {
		// eslint-disable-next-line svelte/prefer-svelte-reactivity -- plain local scratch or imperative bookkeeping, never read reactively; a Svelte reactive collection mutated during a derived throws state_unsafe_mutation
		const buckets = new Map<string, DeliveryBucket>();
		for (const m of [...(envelope?.inbox ?? []), ...(envelope?.outbox ?? [])]) {
			const presentation = describeDelivery(m, now);
			const existing = buckets.get(presentation.label);
			if (existing) {
				existing.count += 1;
			} else {
				buckets.set(presentation.label, {
					label: presentation.label,
					tone: presentation.tone,
					count: 1
				});
			}
		}
		return DELIVERY_LABEL_ORDER.map((label) => buckets.get(label)).filter(
			(b): b is DeliveryBucket => b !== undefined
		);
	});
	const totalCount = $derived((envelope?.inbox?.length ?? 0) + (envelope?.outbox?.length ?? 0));
	const readCount = $derived(deliveryBuckets.find((b) => b.label === 'Read')?.count ?? 0);
	// The Read bucket is said once, in the header; the body lists only what is not read yet.
	const pendingBuckets = $derived(deliveryBuckets.filter((b) => b.label !== 'Read'));
	const readSplit = $derived(
		readCount === totalCount
			? 'all read'
			: readCount === 0
				? 'none read'
				: `${readCount} read, ${totalCount - readCount} unread`
	);

	function retry(): void {
		void store.reload();
	}

	const NEWEST_THREADS_LIMIT = 3;
	let threads = $state<ThreadSummaryDto[]>([]);
	let threadsLoaded = $state(false);

	$effect(() => {
		const sid = sessionId;
		untrack(() => {
			threads = [];
			threadsLoaded = false;
			if (!sid) return;
			getSessionThreads(sid)
				.then((res) => {
					if (sessionId !== sid) return;
					threads = [...res.threads]
						.sort((a, b) => new Date(b.created_at).getTime() - new Date(a.created_at).getTime())
						.slice(0, NEWEST_THREADS_LIMIT);
					threadsLoaded = true;
				})
				.catch(() => {
					if (sessionId !== sid) return;
					threads = [];
					threadsLoaded = true;
				});
		});
	});

	const hasBody = $derived(
		!loaded || !!error || pendingBuckets.length > 0 || (threadsLoaded && threads.length > 0)
	);

	const collapseKey = $derived(`session:${sessionId}:mailbox-open`);
	const commsHref = $derived(
		resolve(`sessions/${encodeURIComponent(sessionId)}/comms` as `sessions/${string}/comms`)
	);
</script>

<SectionCard
	title="Mailbox"
	titleIcon={Inbox}
	ariaLabel="Session mailbox summary"
	collapsible
	expandable={hasBody}
	bordered={!grouped}
	sectionKey={collapseKey}
	defaultCollapsed
	titleTooltip="Delivery-status counts for every message this session has sent or received, plus its newest threads. Read the full inbox, threads, and transcripts on the comms page."
>
	{#snippet headerActions()}
		{#if loaded && !error}
			<span class="mbx-meta">
				{totalCount}
				{totalCount === 1 ? 'message' : 'messages'}{totalCount > 0 ? ` · ${readSplit}` : ''}
			</span>
		{/if}
		<a class="mbx-open-comms" href={commsHref}>
			Open comms
			<ArrowRight size={13} aria-hidden="true" />
		</a>
	{/snippet}
	<div class="mbx-panel-body">
		{#if loading && !loaded}
			<div class="mbx-skeleton" aria-hidden="true">
				<div class="mbx-skel-row mbx-skel-row--short"></div>
			</div>
		{/if}

		{#if error}
			<LoadErrorBanner
				title="Couldn't load mailbox"
				detail={error}
				hint="The mailbox endpoint may not be live yet, or this session has no messages."
				onRetry={retry}
			/>
		{/if}

		{#if loaded && !error}
			{#if pendingBuckets.length > 0}
				<ul class="mbx-counts" role="list">
					{#each pendingBuckets as bucket (bucket.label)}
						<li class="badge-nx {toneBadgeClass(bucket.tone)}">
							{bucket.label}
							{bucket.count}
						</li>
					{/each}
				</ul>
			{/if}

			{#if threadsLoaded && threads.length > 0}
				<div class="mbx-threads">
					<span class="mbx-threads__title">Newest threads</span>
					<ul class="mbx-thread-list" role="list">
						{#each threads as t (t.thread_uuid)}
							<li class="mbx-thread-row">
								<span class="mbx-thread-row__subject">{t.subject}</span>
								<span class="mbx-thread-row__time">{formatRelative(t.last_message_at, now)}</span>
							</li>
						{/each}
					</ul>
				</div>
			{/if}
		{/if}
	</div>
</SectionCard>

<style>
	.mbx-meta {
		font-family: var(--font-mono, monospace);
		font-size: var(--text-caption, 11px);
		color: var(--text-3);
		white-space: nowrap;
	}

	.mbx-panel-body {
		display: flex;
		flex-direction: column;
		gap: 10px;
	}

	.mbx-counts {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-wrap: wrap;
		gap: 6px;
	}

	.mbx-threads {
		display: flex;
		flex-direction: column;
		gap: 4px;
	}

	.mbx-threads__title {
		font-family: var(--font-mono, monospace);
		font-size: max(10px, var(--text-floor, 0px));
		font-weight: 600;
		text-transform: uppercase;
		letter-spacing: 0.06em;
		color: var(--text-3);
	}

	.mbx-thread-list {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
		gap: 4px;
	}

	.mbx-thread-row {
		display: flex;
		align-items: center;
		gap: 8px;
		padding: 4px 6px;
		border-radius: 2px;
		background: var(--surface-card);
	}

	.mbx-thread-row__subject {
		flex: 1;
		min-width: 0;
		overflow-wrap: anywhere;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-1);
	}

	.mbx-thread-row__time {
		flex: none;
		font-family: var(--font-mono, monospace);
		font-size: max(10px, var(--text-floor, 0px));
		color: var(--text-3);
	}

	.mbx-open-comms {
		display: inline-flex;
		align-items: center;
		gap: 4px;
		color: var(--text-2);
		text-decoration: none;
		font-family: var(--font-mono, monospace);
		font-size: var(--text-caption, 11px);
		white-space: nowrap;
		transition: color var(--dur-1) var(--ease-snap);
	}

	.mbx-open-comms:hover {
		color: var(--text-strong);
		text-decoration: underline;
		text-underline-offset: 2px;
	}

	.mbx-open-comms:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}

	.mbx-skeleton {
		display: flex;
		flex-direction: column;
		gap: 6px;
	}

	.mbx-skel-row--short {
		height: 32px;
		border-radius: 2px;
		background: linear-gradient(
			90deg,
			var(--surface-2) 0%,
			var(--surface-shine) 50%,
			var(--surface-2) 100%
		);
		background-size: 200% 100%;
		opacity: 0.7;
	}

	.mbx-skel-row--short {
		animation: mbx-shimmer 1.6s ease-in-out infinite;
	}

	@keyframes mbx-shimmer {
		0% {
			background-position: 200% 0;
		}
		100% {
			background-position: -200% 0;
		}
	}
</style>
