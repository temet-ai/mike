<!--
@component
The five fields of a volatile-line pattern: its name, the regex, the system block it applies to, whether
it is on, and optional notes. The add form and the edit form of /prompts/volatile-lines both render it,
so the two cannot drift apart.
-->
<script module lang="ts">
	export type VolatileBlockIndex = 0 | 1 | 2;

	const BLOCKS: ReadonlyArray<{ index: VolatileBlockIndex; label: string }> = [
		{ index: 0, label: 'Billing header' },
		{ index: 1, label: 'Identity preamble' },
		{ index: 2, label: 'Skeleton and role overlay' }
	];

	/** The block's name, as the table and the radio list both say it. */
	export function blockLabel(index: VolatileBlockIndex): string {
		return BLOCKS[index]!.label;
	}
</script>

<script lang="ts">
	import { Field } from '$lib/components/ui/field';
	import { Checkbox } from '$lib/components/ui/checkbox';
	import * as RadioGroup from '$lib/components/ui/radio-group';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';

	interface Props {
		/** Makes the radio group's name unique when two forms are on one page. */
		idPrefix: string;
		name: string;
		pattern: string;
		blockIndex: VolatileBlockIndex;
		enabled: boolean;
		notes: string;
		/** Placeholders show an example on the add form only. */
		examples?: boolean;
	}

	let {
		idPrefix,
		name = $bindable(),
		pattern = $bindable(),
		blockIndex = $bindable(),
		enabled = $bindable(),
		notes = $bindable(),
		examples = false
	}: Props = $props();

	let picked = $derived(String(blockIndex));
</script>

<div class="vlf">
	<div class="vlf-main">
		<Field
			label="Name"
			bind:value={name}
			maxlength={120}
			autocomplete="off"
			spellcheck={false}
			placeholder={examples ? 'working-directory-line' : undefined}
		/>

		<Field
			bind:value={pattern}
			multiline
			rows={3}
			autocomplete="off"
			spellcheck={false}
			placeholder={examples ? '^Working directory: .+$' : undefined}
		>
			{#snippet label()}
				<span class="vlf-label">
					Pattern (regex)
					<TitleHint
						text="A regular expression, matched per line against the chosen block's text."
						title="Pattern"
						size={12}
					/>
				</span>
			{/snippet}
		</Field>

		<Field label="Notes (optional)" bind:value={notes} multiline rows={2} autocomplete="off" />
	</div>
	<div class="vlf-side">
		<div class="vlf-group" role="group" aria-labelledby="{idPrefix}-block-label">
			<span class="machine vlf-label" id="{idPrefix}-block-label">
				Applies to block
				<TitleHint
					text="Scopes the pattern to one system block: only that block's text is normalised."
					title="Applies to block"
					size={12}
				/>
			</span>
			<RadioGroup.Root
				name="{idPrefix}-block"
				bind:value={picked}
				aria-labelledby="{idPrefix}-block-label"
				onValueChange={(v) => (blockIndex = Number(v) as VolatileBlockIndex)}
			>
				{#each BLOCKS as b (b.index)}
					<RadioGroup.Item
						value={String(b.index)}
						label={b.label}
						description="System block {b.index}"
					/>
				{/each}
			</RadioGroup.Root>
		</div>

		<div class="vlf-enabled">
			<Checkbox bind:checked={enabled} label="Enabled" />
			<TitleHint
				text="When off, the pattern is kept but not applied to the prompt class hash."
				title="Enabled"
				size={12}
			/>
		</div>
	</div>
</div>

<style>
	.vlf {
		display: grid;
		grid-template-columns: minmax(0, 2fr) minmax(0, 1fr);
		gap: var(--space-6);
		align-items: start;
	}

	.vlf-main,
	.vlf-side {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
		min-inline-size: 0;
	}

	.vlf-group {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}

	.vlf-label {
		font-size: var(--text-xs);
		color: var(--text-2);
		display: inline-flex;
		align-items: center;
		gap: var(--space-1);
	}

	.vlf-enabled {
		display: flex;
		align-items: center;
		gap: var(--space-2);
	}
</style>
