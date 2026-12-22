<script lang="ts">
	import { resolve } from '$app/paths';
	import { fleetWindowHours, launcherName, originParts, type OriginPart } from '$lib/sessionOrigin';
	import type { LaunchedFor, SessionLauncher } from '$lib/types';

	interface Props {
		sessionId: string;
		project: string | null;
		launcher: SessionLauncher | null | undefined;
		launchedFor: LaunchedFor | null | undefined;
		lastSeen: string;
	}

	const { sessionId, project, launcher, launchedFor, lastSeen }: Props = $props();

	const name = $derived(launcherName(launcher));
	const parts = $derived(originParts(launcher, launchedFor));
	const fleetHref = $derived.by(() => {
		const params = new URLSearchParams([
			...(project ? [['project', project]] : []),
			['node', sessionId],
			['window', String(fleetWindowHours(lastSeen, Date.now()))]
		]);
		return resolve(`/fleet?${params.toString()}` as `/fleet?${string}`);
	});
</script>

{#snippet partView(part: OriginPart)}
	{#if part.kind === 'issue'}
		<a
			href={part.href}
			class="session-origin__link"
			target="_blank"
			rel="external noopener noreferrer"
		>
			{part.text}
		</a>
	{:else if part.kind === 'session'}
		<a
			href={resolve(`sessions/${encodeURIComponent(part.sessionId)}` as `sessions/${string}`)}
			class="session-origin__link"
		>
			{part.text}
		</a>
	{:else if part.kind === 'fleet'}
		<a href={fleetHref} class="session-origin__link">{part.text}</a>
	{:else}
		<span>{part.text}</span>
	{/if}
{/snippet}

{#if name}
	<span class="session-origin" data-slot="session-origin">
		<span class="session-origin__sep" aria-hidden="true">·</span>
		Started by {name}
		{#if parts.length > 0}
			<span class="session-origin__sep" aria-hidden="true">·</span>
			{#each parts as part, i (i)}
				{i > 0 ? ' ' : ''}{@render partView(part)}
			{/each}
		{/if}
	</span>
{/if}

<style>
	.session-origin {
		min-width: 0;
		overflow-wrap: anywhere;
	}
	.session-origin__sep {
		color: var(--text-3);
	}
	.session-origin__link {
		color: var(--text-2);
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.session-origin__link:hover {
		color: var(--text-strong);
	}
	.session-origin__link:focus-visible {
		outline: none;
		box-shadow: 0 0 0 2px var(--interactive-focus-ring);
		border-radius: 2px;
	}
</style>
