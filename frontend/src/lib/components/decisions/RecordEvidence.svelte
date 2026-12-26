<script lang="ts">
	import { CircleCheck, CircleDashed, CircleX } from '@lucide/svelte';
	import type { LaterEvidence } from '$lib/api/decisions';
	import { StatusMark, type StatusMarkTone } from '$lib/components/ui/status-mark';
	import { formatMoment, NO_VALUE } from '$lib/decisions/format';
	import { answerWord, writerWord } from '$lib/decisions/words';
	import Part from './Part.svelte';

	interface Props {
		/** Undefined when this mike does not send it. */
		later?: LaterEvidence[];
		/** Whether to name the question each entry is about. */
		several?: boolean;
	}

	const { later, several = false }: Props = $props();

	const entries = $derived([...(later ?? [])].sort((a, b) => Date.parse(b.at) - Date.parse(a.at)));

	/** Colour is kept for proof. A clue and a reviewer's answer stay grey. */
	function lookOf(entry: LaterEvidence): {
		icon: typeof CircleCheck;
		tone: StatusMarkTone;
		label: string;
	} {
		const { group, verdict, value, writer } = entry;
		const right = verdict === 'right';
		const icon = verdict === null ? CircleDashed : right ? CircleCheck : CircleX;
		const answer = value === null ? null : answerWord(value);
		if (group === 'proven' && verdict !== null)
			return right
				? { icon, tone: 'success', label: 'Proven right' }
				: {
						icon,
						tone: 'danger',
						label: `Proven wrong${answer === null ? '' : `. Right answer: ${answer}`}`
					};
		if (group === 'agreement') {
			const who = writerWord(writer);
			const label = right
				? `${who} gave the same answer`
				: answer === null
					? `${who} gave a different answer`
					: `${who} answered ${answer}`;
			return { icon, tone: 'quiet', label };
		}
		if (group === 'partial' && verdict !== null)
			return { icon, tone: 'quiet', label: right ? 'Points to right' : 'Points to wrong' };
		return { icon: CircleDashed, tone: 'quiet', label: answer ?? 'Outcome not known' };
	}
</script>

<Part title="Later evidence">
	{#if later === undefined}
		<p class="quiet">{NO_VALUE}</p>
	{:else}
		<ul>
			{#each entries as entry, i (i)}
				{@const look = lookOf(entry)}
				<li>
					<StatusMark icon={look.icon} tone={look.tone} label={look.label} />
					<div class="under">
						{[
							several ? entry.question_key : null,
							entry.source,
							writerWord(entry.writer),
							formatMoment(entry.at)
						]
							.filter(Boolean)
							.join(', ')}
					</div>
				</li>
			{:else}
				<li class="quiet">Nothing after this decision has shown the right answer.</li>
			{/each}
		</ul>
	{/if}
</Part>

<style>
	ul {
		margin: 0;
		padding: 0;
		list-style: none;
	}
	li + li {
		margin-top: var(--space-3);
	}
	.under {
		margin-top: 2px;
		padding-left: calc(12px + var(--space-1));
		color: var(--text-3);
		font-size: var(--text-xs);
		overflow-wrap: anywhere;
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
</style>
