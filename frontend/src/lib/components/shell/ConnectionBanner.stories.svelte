<script module lang="ts">
	import { tick } from 'svelte';
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, fn, userEvent, waitFor } from 'storybook/test';
	import type { ConnectionState } from '$lib/types';
	import ConnectionBanner from './ConnectionBanner.svelte';
	import { proxyEvents } from '$lib/ws.svelte';

	// The stubbed stream's `state` is a plain field. Reading it through `moves` lets `moveTo`
	// change the state under a mounted banner, while a template may still assign it.
	let moves = $state(0);
	let connection: ConnectionState = proxyEvents.state;
	Object.defineProperty(proxyEvents, 'state', {
		configurable: true,
		enumerable: true,
		get: () => {
			void moves;
			return connection;
		},
		set: (next: ConnectionState) => {
			connection = next;
		}
	});

	async function moveTo(next: ConnectionState): Promise<void> {
		connection = next;
		moves += 1;
		await tick();
	}

	/** How far the banner pushes down the content below it. */
	function bannerRoom(canvasElement: HTMLElement): number {
		const frame = canvasElement.querySelector('[data-testid="frame"]')!;
		const below = canvasElement.querySelector('[data-testid="below"]')!;
		return below.getBoundingClientRect().top - frame.getBoundingClientRect().top;
	}

	let connectSpy = fn();

	function armConnectSpy(): void {
		connectSpy = fn();
		proxyEvents.connect = connectSpy;
	}

	function slotText(canvasElement: HTMLElement, slot: string): string {
		return (canvasElement.querySelector(`[data-slot="${slot}"]`)?.textContent ?? '')
			.replace(/\s+/g, ' ')
			.trim();
	}

	const { Story } = defineMeta({
		title: 'Shell/ConnectionBanner',
		component: ConnectionBanner,
		tags: ['autodocs']
	});
</script>

<Story
	name="Hidden"
	tags={['interactive']}
	play={async ({ canvasElement }) => {
		expect(canvasElement.querySelector('[data-slot="connection-banner"]')).toBeNull();
		expect(canvasElement.textContent).toContain('Banner renders nothing when connected.');
	}}
>
	{#snippet template()}
		{@const _ = proxyEvents.state = 'connected'}
		{@const __ = armConnectSpy()}
		<div class="bg-[var(--surface-bg)] p-4 w-[600px]">
			<p class="text-xs text-[var(--text-2)] mb-2">Banner renders nothing when connected.</p>
			<ConnectionBanner visibilityDelayMs={0} />
			<p class="text-xs text-[var(--text-3)] mt-2">(no banner above)</p>
		</div>
	{/snippet}
</Story>

<Story
	name="First connection"
	tags={['interactive']}
	play={async ({ canvasElement }) => {
		await moveTo('connecting');
		expect(canvasElement.querySelector('[data-slot="connection-banner"]')).toBeNull();
		expect(bannerRoom(canvasElement)).toBe(0);

		// The first attempt failed.
		await moveTo('reconnecting');
		await waitFor(
			() => {
				expect(slotText(canvasElement, 'connection-banner-title')).toBe(
					'Reconnecting to inspect API…'
				);
			},
			{ timeout: 6000 }
		);
		expect(bannerRoom(canvasElement)).toBeGreaterThan(0);

		await moveTo('connected');
		expect(canvasElement.querySelector('[data-slot="connection-banner"]')).toBeNull();
		expect(bannerRoom(canvasElement)).toBe(0);

		// The connection was lost and the stream gave up.
		await moveTo('disconnected');
		expect(slotText(canvasElement, 'connection-banner-title')).toBe(
			'Cannot reach this instance’s inspect API.'
		);
		expect(bannerRoom(canvasElement)).toBeGreaterThan(0);
	}}
>
	{#snippet template()}
		<!-- What the stream reports before the layout asks it to connect. -->
		{@const _ = proxyEvents.state = 'disconnected'}
		<div class="bg-[var(--surface-bg)] w-[700px]" data-testid="frame">
			<ConnectionBanner />
			<p class="p-4 text-xs text-[var(--text-2)]" data-testid="below">The page below the banner.</p>
		</div>
	{/snippet}
</Story>

<Story
	name="Disconnected"
	tags={['interactive']}
	play={async ({ canvasElement }) => {
		await waitFor(() => {
			expect(slotText(canvasElement, 'connection-banner-title')).toBe(
				'Cannot reach this instance’s inspect API.'
			);
		});
		const retry = canvasElement.querySelector(
			'[data-slot="connection-banner-retry"]'
		) as HTMLButtonElement | null;
		const docs = canvasElement.querySelector(
			'[data-slot="connection-banner-docs"]'
		) as HTMLAnchorElement | null;
		expect(retry).not.toBeNull();
		await userEvent.click(retry!);
		expect(connectSpy).toHaveBeenCalledTimes(1);
		expect(docs?.getAttribute('href')).toContain('/help/docs/recovery-and-maintenance');
		expect(docs?.hasAttribute('target')).toBe(false);
	}}
>
	{#snippet template()}
		{@const _ = proxyEvents.state = 'disconnected'}
		{@const __ = armConnectSpy()}
		<div class="bg-[var(--surface-bg)] w-[700px]">
			<ConnectionBanner visibilityDelayMs={0} />
		</div>
	{/snippet}
</Story>

<Story
	name="Reconnecting"
	tags={['interactive']}
	play={async ({ canvasElement }) => {
		await waitFor(() => {
			expect(slotText(canvasElement, 'connection-banner-title')).toBe(
				'Reconnecting to inspect API…'
			);
		});
		expect(canvasElement.querySelector('[data-slot="connection-banner-retry"]')).toBeNull();
		expect(canvasElement.querySelector('[data-slot="connection-banner-docs"]')).toBeNull();
	}}
>
	{#snippet template()}
		{@const _ = proxyEvents.state = 'reconnecting'}
		{@const __ = armConnectSpy()}
		<div class="bg-[var(--surface-bg)] w-[700px]">
			<ConnectionBanner visibilityDelayMs={0} />
		</div>
	{/snippet}
</Story>
