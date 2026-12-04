<script module lang="ts">
	import { resolve } from '$app/paths';
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect } from 'storybook/test';
	import FlowHeaderBand from './FlowHeaderBand.svelte';
	import { FLEET_PEER_ID, FLEET_SESSION_ID } from '$lib/session-flow/__fixtures__/fleet';

	const { Story } = defineMeta({
		title: 'Sessions/SessionFlow/FlowHeaderBand',
		component: FlowHeaderBand,
		tags: ['autodocs']
	});
</script>

<Story
	name="Identity"
	args={{
		sessionId: FLEET_SESSION_ID,
		peerId: FLEET_PEER_ID,
		startedAt: '2026-09-10T12:00:00Z',
		agentCount: 24,
		title: 'Fleet build — 24 delegated agents',
		timelineHref: resolve(
			`sessions/${FLEET_SESSION_ID}?view=requests` as `sessions/${string}?${string}`
		)
	}}
	play={async ({ canvas }) => {
		await expect(canvas.getByText('Session flow')).toBeVisible();
		await expect(canvas.getByText('Fleet build — 24 delegated agents')).toBeVisible();
		await expect(
			canvas.getByText(
				`${FLEET_SESSION_ID} + peer ${FLEET_PEER_ID} · 10 Sep 2026 · 24 AGENTS DISPATCHED`
			)
		).toBeVisible();
		const link = canvas.getByRole('link', { name: 'Timeline ↗' });
		await expect(link).toHaveAttribute('href', `/sessions/${FLEET_SESSION_ID}?view=requests`);
		await expect(canvas.queryByRole('button', { name: 'Session flow' })).not.toBeInTheDocument();
	}}
/>

<Story
	name="Partly loaded, agent with no dispatch"
	args={{
		sessionId: FLEET_SESSION_ID,
		peerId: null,
		startedAt: '2026-09-10T12:00:00Z',
		agentCount: 0,
		agentsNote: '· 1 WITH NO DISPATCH FOUND',
		title: null,
		partial: {
			complete: 11,
			total: 14,
			reasons: ['Browser data limit reached; remaining coverage is unloaded']
		},
		timelineHref: resolve(
			`sessions/${FLEET_SESSION_ID}?view=requests` as `sessions/${string}?${string}`
		)
	}}
	play={async ({ canvas }) => {
		await expect(canvas.getByText(/0 agents dispatched · 1 with no dispatch found/i)).toBeVisible();
		await expect(canvas.getByText(/^partly loaded · 11 of 14 record types/i)).toBeVisible();
		await expect(canvas.queryByText(/stale/i)).not.toBeInTheDocument();
		// One row: the details, the tag and the button share a line even with no session name.
		const meta = canvas
			.getByText(/0 agents dispatched · 1 with no dispatch found/i)
			.getBoundingClientRect();
		const tag = canvas.getByText(/^partly loaded/i).getBoundingClientRect();
		const link = canvas.getByRole('link', { name: 'Timeline ↗' }).getBoundingClientRect();
		await expect(Math.abs(meta.top + meta.height / 2 - (tag.top + tag.height / 2))).toBeLessThan(
			12
		);
		await expect(Math.abs(link.top + link.height / 2 - (tag.top + tag.height / 2))).toBeLessThan(
			12
		);
	}}
/>

<Story
	name="Partly loaded, dispatches not loaded"
	args={{
		sessionId: FLEET_SESSION_ID,
		peerId: null,
		startedAt: '2026-09-10T12:00:00Z',
		agentCount: 37,
		agentsLabel: 'AGENTS',
		agentsNote: '· DISPATCHES NOT LOADED',
		title: null,
		partial: {
			complete: 5,
			total: 14,
			reasons: ['Browser data limit reached; remaining coverage is unloaded']
		},
		timelineHref: resolve(
			`sessions/${FLEET_SESSION_ID}?view=requests` as `sessions/${string}?${string}`
		)
	}}
	play={async ({ canvas }) => {
		await expect(canvas.getByText(/37 agents · dispatches not loaded/i)).toBeVisible();
		await expect(canvas.queryByText(/no dispatch found/i)).not.toBeInTheDocument();
	}}
/>
