<script lang="ts">
	import { ShipWheel } from '@lucide/svelte';
	import { untrack } from 'svelte';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import SessionSteeringSection from './SessionSteeringSection.svelte';
	import { steererTally, type SteererListRow } from './steererList';
	import { getSessionEnrolments, getSessionSteering, getVerifierCounts } from '$lib/api/steering';
	import type { SessionEnrolmentRow, SessionSteeringRow, VerifierCounts } from '$lib/api/steering';
	import { proxyEvents } from '$lib/ws.svelte';

	interface Props {
		sessionId: string;
		now: number;
		verifierEnabled: boolean;
		grouped?: boolean;
	}

	let { sessionId, now, verifierEnabled, grouped = false }: Props = $props();

	const scpExpandKey = $derived(`session:${sessionId}:controls-expanded`);

	let enrolments = $state<SessionEnrolmentRow[]>([]);
	let steeringRows = $state<SessionSteeringRow[]>([]);
	let verifierCounts = $state<VerifierCounts | null>(null);
	let steeringReloadKey = $state(0);

	let prevSteerersSid = '';
	$effect(() => {
		const sid = sessionId;
		untrack(() => {
			if (sid === prevSteerersSid) return;
			prevSteerersSid = sid;
			enrolments = [];
			steeringRows = [];
			verifierCounts = null;
		});
	});

	$effect(() => {
		const sid = sessionId;
		void steeringReloadKey;
		untrack(() => {
			if (!sid) return;
			getSessionEnrolments(sid)
				.then((rows) => {
					if (sessionId === sid) enrolments = rows;
				})
				.catch(() => {
					if (sessionId === sid) enrolments = [];
				});
			getVerifierCounts(sid)
				.then((c) => {
					if (sessionId === sid) verifierCounts = c;
				})
				.catch(() => {
					if (sessionId === sid) verifierCounts = null;
				});
			getSessionSteering(sid)
				.then((rows) => {
					if (sessionId === sid) steeringRows = rows;
				})
				.catch(() => {
					if (sessionId === sid) steeringRows = [];
				});
		});
	});

	let steerersRefetchTimer: ReturnType<typeof setTimeout> | null = null;
	let steerersProcessedEvents = 0;
	$effect(() => {
		const total = proxyEvents.totalEvents;
		untrack(() => {
			if (total === steerersProcessedEvents) return;
			const start = Math.max(steerersProcessedEvents, total - 200);
			for (let i = start; i < total; i++) {
				const ev = proxyEvents.at(i);
				if (!ev) continue;
				if (
					ev.type === 'RowChanged' &&
					ev.table === 'interventions' &&
					(ev.session_id === null || ev.session_id === sessionId)
				) {
					if (steerersRefetchTimer) clearTimeout(steerersRefetchTimer);
					steerersRefetchTimer = setTimeout(() => {
						steerersRefetchTimer = null;
						steeringReloadKey += 1;
					}, 800);
					break;
				}
			}
			steerersProcessedEvents = total;
		});
	});

	const steererRows = $derived.by<SteererListRow[]>(() => {
		const stats: Record<string, { evaluated: number; fired: number }> = {};
		for (const row of steeringRows) {
			if (!row.verdict) continue;
			const key = row.steerer_name ?? `intervention-${row.intervention_id}`;
			const stat = (stats[key] ??= { evaluated: 0, fired: 0 });
			stat.evaluated += 1;
			if (row.verdict === 'fired') stat.fired += 1;
		}
		const list: SteererListRow[] = [];
		const seen: string[] = [];
		for (const e of enrolments) {
			if (e.disenrolled_at !== null) continue;
			const key = e.steerer_name ?? `enrolment-${e.enrolment_id}`;
			seen.push(key);
			const stat = stats[key];
			list.push({
				key,
				name: e.steerer_display_name ?? e.steerer_name ?? 'unknown',
				mode: e.mode,
				authority: e.authority,
				enrolmentId: e.enrolment_id,
				tally:
					key === 'verifier' && verifierCounts
						? verifierTally(verifierCounts)
						: steererTally(stat?.evaluated ?? 0, stat?.fired ?? 0)
			});
		}
		for (const row of steeringRows) {
			if (!row.verdict) continue;
			const key = row.steerer_name ?? `intervention-${row.intervention_id}`;
			if (seen.includes(key)) continue;
			seen.push(key);
			const stat = stats[key] ?? { evaluated: 0, fired: 0 };
			list.push({
				key,
				name: row.steerer_display_name ?? row.steerer_name ?? 'unknown',
				mode: row.mode,
				authority: row.authority,
				enrolmentId: null,
				tally: steererTally(stat.evaluated, stat.fired)
			});
		}
		if (verifierEnabled && !seen.includes('verifier')) {
			list.push({
				key: 'verifier',
				name: 'Verifier',
				mode: null,
				authority: null,
				enrolmentId: null,
				tally: verifierCounts ? verifierTally(verifierCounts) : steererTally(0, 0)
			});
		}
		return list;
	});

	function verifierTally(c: VerifierCounts): string {
		return steererTally(c.evaluated ?? 0, c.fired, c.delivered);
	}

	const metaLabel = $derived(
		steererRows.length > 0
			? `${steererRows.length} ${steererRows.length === 1 ? 'steerer' : 'steerers'}`
			: ''
	);
</script>

<SectionCard
	title="Session controls"
	titleIcon={ShipWheel}
	titleTooltip="Steerers are background evaluators that watch the session for drift, such as a false done claim or scope deviation, and nudge the agent on the next turn. Each entry shows how many times it evaluated and whether it fired."
	collapsible
	bordered={!grouped}
	sectionKey={scpExpandKey}
	defaultCollapsed
>
	{#snippet headerActions()}
		{#if steererRows.length > 0}
			<span class="scp-meta">{metaLabel}</span>
		{/if}
	{/snippet}
	<div class="scp-body">
		<SessionSteeringSection
			{sessionId}
			{now}
			embedded
			steerers={steererRows}
			onChanged={() => (steeringReloadKey += 1)}
		/>
	</div>
</SectionCard>

<style>
	.scp-body {
		display: flex;
		flex-direction: column;
		gap: var(--space-2, 8px);
	}

	.scp-meta {
		font-family: var(--font-mono, monospace);
		font-size: var(--text-caption, 11px);
		color: var(--text-3);
		text-align: right;
		white-space: normal;
	}
</style>
