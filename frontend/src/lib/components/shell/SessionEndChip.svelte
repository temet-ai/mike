<script lang="ts">
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import Badge from '$lib/components/shared/Badge.svelte';
	import * as Popover from '$lib/components/ui/popover';
	import SessionVerdictHistory from './SessionVerdictHistory.svelte';

	interface EndFields {
		end_label?: string | null;
		end_source?: string | null;
		end_rule?: string | null;
		end_confidence?: string | null;
		end_evidence?: string | null;
		failure_tags?: string[];
	}

	let { end, sessionId = '' }: { end: EndFields; sessionId?: string } = $props();

	const TIPS: Record<string, string> = {
		done: 'The operator got what they asked for and stopped.',
		closed_in_frustration:
			'The operator closed the session unhappy; its final turn counts as a correction.',
		cut_off_neutral:
			'The session stopped for a reason outside the work, such as a limit or a restart.',
		fleet_seat: 'A fleet seat that ran its brief; its end says nothing about the operator.',
		program_run: 'A program started this session, so its end says nothing about the operator.',
		unclear: 'The evidence does not say why the session ended.'
	};

	const label = $derived(end.end_label ?? null);
	/** A label set on a page of mike. No row says who chose it. */
	const source = $derived(
		end.end_source === 'operator' ? 'unverified review' : (end.end_source ?? 'llm')
	);
	const origin = $derived(end.end_rule ? `rule ${end.end_rule}` : source);
	const tip = $derived(
		[label ? TIPS[label] : '', end.end_evidence ? `Evidence: ${end.end_evidence}` : '']
			.filter(Boolean)
			.join(' ')
	);
</script>

{#if label}
	<span class="inline-flex flex-wrap items-center gap-1" data-session-end={label}>
		<Tooltip text={tip}>
			<Badge
				variant={label === 'closed_in_frustration' ? 'chip-active' : 'chip-muted'}
				data-end-axis="label"
			>
				{label.replaceAll('_', ' ')}
			</Badge>
		</Tooltip>
		<Badge variant="chip-muted" data-end-axis="origin">{origin}</Badge>
		{#if end.end_confidence}
			<Badge variant="chip-muted" data-end-axis="confidence">{end.end_confidence}</Badge>
		{/if}
		{#each end.failure_tags ?? [] as tag (tag)}
			<Badge variant="chip-muted" data-end-axis="tag">{tag.replaceAll('_', ' ')}</Badge>
		{/each}
		{#if sessionId}
			<Popover.Root>
				<Popover.Trigger
					class="text-micro text-[var(--text-faint)] hover:text-[var(--text-strong)] focus-visible:ring-1 focus-visible:ring-[var(--interactive-focus-ring)]"
				>
					verdict history
				</Popover.Trigger>
				<Popover.Content align="start" class="w-[min(26rem,calc(100vw-2rem))] p-3">
					<SessionVerdictHistory {sessionId} />
				</Popover.Content>
			</Popover.Root>
		{/if}
	</span>
{/if}
