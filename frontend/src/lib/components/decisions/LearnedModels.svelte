<script lang="ts">
	import { CircleCheck, CircleDashed, CircleOff, CircleX } from '@lucide/svelte';
	import { tick } from 'svelte';
	import { resolve } from '$app/paths';
	import type { LearnedModels, MachineUse, SelectedModel } from '$lib/api/decisions';
	import { Button } from '$lib/components/ui/button';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { Field } from '$lib/components/ui/field';
	import { StatusMark, type StatusMarkTone } from '$lib/components/ui/status-mark';
	import { capital, formatCount, formatMoment, NO_VALUE } from '$lib/decisions/format';
	import { chosenFor } from '$lib/decisions/learning';
	import { axisWord, loadWord } from '$lib/decisions/words';

	/**
	 * Four facts that are easy to mistake for one another: a model is chosen, learned models are
	 * switched on, a machine has loaded it, and it answers. Each has its own words and place.
	 */
	interface Props {
		/** Undefined when this mike does not send it. */
		learned?: LearnedModels;
		/** Who answers while no learned model is chosen. */
		otherwise?: string;
		/** Answers null once the model is out of use and the point is read again, or why it was refused. */
		onTakeBack?: (model: SelectedModel, reason: string) => Promise<string | null>;
	}

	const { learned, otherwise = '', onTakeBack }: Props = $props();

	const SELECTED: DataTableColumn[] = [
		{ key: 'question', label: 'Question', width: '240px' },
		{ key: 'model', label: 'Chosen model', width: '150px' },
		{ key: 'since', label: 'Since', width: '120px' },
		{ key: 'reason', label: 'Why it was chosen' },
		{ key: 'action', label: 'Change', width: '190px', align: 'end' }
	];
	const MACHINES: DataTableColumn[] = [
		{ key: 'machine', label: 'Machine', width: '150px' },
		{ key: 'question', label: 'Question', width: '220px' },
		{ key: 'loaded', label: 'Loaded' },
		{ key: 'served', label: 'Answers in this window', width: '190px', align: 'end' },
		{ key: 'with', label: 'Last answered with', width: '190px' },
		{ key: 'last', label: 'Last', width: '120px', align: 'end' }
	];
	const LOOK: Partial<Record<string, { icon: typeof CircleCheck; tone: StatusMarkTone }>> = {
		loaded: { icon: CircleCheck, tone: 'success' },
		corrupt: { icon: CircleX, tone: 'danger' },
		too_new: { icon: CircleX, tone: 'danger' },
		stopped: { icon: CircleOff, tone: 'quiet' }
	};

	const selected = $derived(learned?.selected ?? []);
	const machines = $derived(learned?.machines ?? []);
	const here = $derived(learned?.here ?? null);

	const keyOf = (model: SelectedModel) =>
		[model.kind, model.variant, model.axis, model.model].join('/');

	let asking = $state<string | null>(null);
	let reason = $state('');
	let refusal = $state<string | null>(null);
	let busy = $state(false);
	let form = $state<HTMLElement | null>(null);

	async function ask(model: SelectedModel): Promise<void> {
		asking = keyOf(model);
		reason = '';
		refusal = null;
		await tick();
		form?.querySelector('textarea')?.focus();
	}

	async function takeBack(event: SubmitEvent, model: SelectedModel): Promise<void> {
		event.preventDefault();
		if (busy || reason.trim() === '' || !onTakeBack) return;
		busy = true;
		refusal = null;
		const refused = await onTakeBack(model, reason.trim());
		busy = false;
		if (refused === null) asking = null;
		else refusal = refused;
	}

	function servedWith(use: MachineUse): string {
		return use.served_model === null ? 'model not recorded' : `model ${use.served_model}`;
	}
	function isEarlier(of: LearnedModels, use: MachineUse): boolean {
		const chosen = chosenFor(of, use);
		return chosen !== null && use.served_model !== null && use.served_model !== chosen;
	}
</script>

{#if learned === undefined}
	<p class="quiet">{NO_VALUE}</p>
{:else}
	{#if learned.switched_on === false}
		<p class="off">
			<CircleOff size={13} aria-hidden="true" />
			<span>
				{selected.length > 0
					? 'Fitted models are switched off, so none of these answers.'
					: 'Fitted models are switched off.'}
				<a class="link" href={resolve('/settings/steering#setting-decision_labels.fitted_models')}>
					Open the setting
				</a>
			</span>
		</p>
	{/if}
	{#if selected.length > 0}
		<DataTable label="Chosen models" columns={SELECTED}>
			{#each selected as model (keyOf(model))}
				<tbody data-model={model.model}>
					<DataTableRow>
						<DataTableCell>
							{axisWord(model.axis)}
							<div class="under">{model.variant}</div>
						</DataTableCell>
						<DataTableCell>
							model {model.model}
						</DataTableCell>
						<DataTableCell>{formatMoment(model.since)}</DataTableCell>
						<DataTableCell>{capital(model.reason)}</DataTableCell>
						<DataTableCell align="end">
							<Button
								variant="outline"
								size="sm"
								onclick={() => void ask(model)}
								disabled={busy || onTakeBack === undefined || asking === keyOf(model)}
								aria-expanded={asking === keyOf(model)}
								aria-label="Take model {model.model} out of use"
							>
								Take out of use
							</Button>
						</DataTableCell>
					</DataTableRow>
					{#if asking === keyOf(model)}
						<tr>
							<td class="back" colspan={SELECTED.length}>
								<form bind:this={form} onsubmit={(event) => void takeBack(event, model)}>
									<p>
										mike goes back to its usual answer for this question. The model and its figures
										are kept.
									</p>
									<Field
										label="Reason"
										multiline
										rows={2}
										bind:value={reason}
										required
										disabled={busy}
										error={refusal}
									/>
									<div class="back__actions">
										<Button
											type="submit"
											variant="destructive"
											disabled={busy || reason.trim() === ''}
										>
											{busy ? 'Taking out of use' : 'Take out of use'}
										</Button>
										<Button variant="ghost" onclick={() => (asking = null)} disabled={busy}>
											Cancel
										</Button>
									</div>
								</form>
							</td>
						</tr>
					{/if}
				</tbody>
			{/each}
		</DataTable>
	{:else}
		<p class="quiet">No learned model is chosen. {otherwise}</p>
	{/if}

	{#if typeof here?.lesson_model === 'number'}
		<p class="here">{here.machine ?? 'This mike'} has model {here.lesson_model} loaded.</p>
	{/if}

	{#if machines.length > 0}
		<div class="machines">
			<DataTable label="Learned models by machine" columns={MACHINES}>
				<tbody>
					{#each machines as use (`${use.machine}/${use.variant}/${use.axis}`)}
						<DataTableRow>
							<DataTableCell>{use.machine}</DataTableCell>
							<DataTableCell>
								{axisWord(use.axis)}
								<div class="under">{use.variant}</div>
							</DataTableCell>
							<DataTableCell>
								{#if use.loaded === null || use.loaded === undefined}
									<span class="quiet">not reported</span>
								{:else}
									{@const look = LOOK[use.loaded] ?? { icon: CircleDashed, tone: 'quiet' }}
									<StatusMark icon={look.icon} label={loadWord(use.loaded)} tone={look.tone} />
									{#if typeof use.loaded_model === 'number'}
										<div class="under under--mark">
											model {use.loaded_model}, {formatMoment(use.loaded_at)}
										</div>
									{/if}
									{#if use.error}<div class="under under--mark">{use.error}</div>{/if}
								{/if}
							</DataTableCell>
							<DataTableCell align="end" mono>
								{#if use.served > 0}
									{formatCount(use.served)}
								{:else}
									<span class="quiet">0</span>
								{/if}
							</DataTableCell>
							<DataTableCell>
								{#if use.last_served_at}
									{servedWith(use)}
									{#if isEarlier(learned, use)}
										<div class="under">an earlier model</div>
									{/if}
								{:else}
									<span class="quiet">no answer in 28 days</span>
								{/if}
							</DataTableCell>
							<DataTableCell align="end">
								{#if use.last_served_at}
									{formatMoment(use.last_served_at)}
								{:else}
									<span class="sr-only">none</span>
								{/if}
							</DataTableCell>
						</DataTableRow>
					{/each}
				</tbody>
			</DataTable>
		</div>
	{:else if selected.some((model) => model.kind === 'shared')}
		<p class="here quiet">No machine has loaded a chosen model or answered with one yet.</p>
	{:else if selected.length > 0}
		<p class="here quiet">No machine has answered with the chosen model yet.</p>
	{/if}
{/if}

<style>
	.off {
		display: flex;
		align-items: center;
		gap: var(--space-2);
		margin-bottom: var(--space-3);
		color: var(--status-warning-fg);
		font-size: var(--text-sm);
	}
	.quiet {
		color: var(--text-3);
		font-size: var(--text-sm);
	}
	.under {
		color: var(--text-3);
		font-size: var(--text-xs);
	}
	.under--mark {
		padding-left: calc(12px + var(--space-1));
	}
	.back {
		padding: var(--space-3) 0 var(--space-4);
		border-bottom: var(--hairline) solid var(--border-subtle);
		color: var(--text-2);
		font-size: var(--text-sm);
	}
	.back > form {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
	.back__actions {
		display: flex;
		gap: var(--space-2);
	}
	.here {
		margin-top: var(--space-4);
		font-size: var(--text-sm);
	}
	.here:not(.quiet) {
		color: var(--text-2);
	}
	.machines {
		margin-top: var(--space-5);
	}
	.link {
		margin-left: var(--space-2);
		color: var(--interactive-active-fg);
		text-underline-offset: 2px;
	}
	.link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
