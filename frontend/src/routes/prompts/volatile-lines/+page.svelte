<script lang="ts">
	import { onMount } from 'svelte';
	import { resolve } from '$app/paths';
	import {
		ApiError,
		createVolatileLine,
		deleteVolatileLine,
		listVolatileLines,
		patchVolatileLine
	} from '$lib/api';
	import type { VolatileLinePattern, VolatileLinePatternCreate } from '$lib/types';
	import { ArrowLeft, Pencil, Trash2 } from '@lucide/svelte';
	import { onApiCacheUpdate } from '$lib/stores/cache/apiCache.svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import VolatileLineFields, {
		blockLabel,
		type VolatileBlockIndex
	} from '$lib/components/prompts/VolatileLineFields.svelte';
	import { Button } from '$lib/components/ui/button';
	import { Switch } from '$lib/components/ui/switch';
	import * as DataTable from '$lib/components/ui/data-table';

	const COLUMNS: DataTable.DataTableColumn[] = [
		{ key: 'name', label: 'Name' },
		{ key: 'pattern', label: 'Pattern' },
		{ key: 'block', label: 'Block' },
		{ key: 'enabled', label: 'On' },
		{ key: 'actions', label: 'Actions', align: 'end' }
	];

	let patterns = $state<VolatileLinePattern[]>([]);
	let loading = $state(false);
	let initialized = $state(false);
	let listError = $state<string | null>(null);

	async function refresh(): Promise<void> {
		loading = true;
		try {
			patterns = await listVolatileLines();
			listError = null;
		} catch (err) {
			listError = err instanceof ApiError ? err.message : String(err);
		} finally {
			loading = false;
			initialized = true;
		}
	}

	onMount(() => {
		void refresh();
		const unsub = onApiCacheUpdate(
			'/api/volatile-lines',
			() => {
				void refresh();
			},
			{ prefix: true }
		);
		return () => {
			unsub();
		};
	});

	let formName = $state('');
	let formPattern = $state('');
	let formBlockIndex = $state<VolatileBlockIndex>(2);
	let formEnabled = $state(true);
	let formNotes = $state('');
	let formError = $state<string | null>(null);
	let formSubmitting = $state(false);

	function resetForm(): void {
		formName = '';
		formPattern = '';
		formBlockIndex = 2;
		formEnabled = true;
		formNotes = '';
		formError = null;
	}

	const formCanSubmit = $derived(
		!formSubmitting && formName.trim().length > 0 && formPattern.length > 0
	);

	async function submitAdd(e: Event): Promise<void> {
		e.preventDefault();
		if (!formCanSubmit) return;
		formSubmitting = true;
		formError = null;
		try {
			const body: VolatileLinePatternCreate = {
				name: formName.trim(),
				pattern: formPattern,
				applies_to_block_index: formBlockIndex,
				enabled: formEnabled,
				notes: formNotes.length > 0 ? formNotes : null
			};
			const created = await createVolatileLine(body);
			patterns = [...patterns, created];
			resetForm();
		} catch (err) {
			formError = err instanceof ApiError ? err.message : String(err);
		} finally {
			formSubmitting = false;
		}
	}

	let editingId = $state<string | null>(null);
	let editName = $state('');
	let editPattern = $state('');
	let editBlockIndex = $state<VolatileBlockIndex>(2);
	let editEnabled = $state(true);
	let editNotes = $state('');
	let editError = $state<string | null>(null);
	let editSubmitting = $state(false);

	function beginEdit(p: VolatileLinePattern): void {
		editingId = p.id;
		editName = p.name;
		editPattern = p.pattern;
		editBlockIndex = p.applies_to_block_index;
		editEnabled = p.enabled;
		editNotes = p.notes ?? '';
		editError = null;
		if (confirmDeleteId === p.id) confirmDeleteId = null;
	}

	function cancelEdit(): void {
		editingId = null;
		editError = null;
	}

	async function submitEdit(e: Event): Promise<void> {
		e.preventDefault();
		if (editingId === null || editSubmitting) return;
		editSubmitting = true;
		editError = null;
		try {
			const updated = await patchVolatileLine(editingId, {
				name: editName.trim(),
				pattern: editPattern,
				applies_to_block_index: editBlockIndex,
				enabled: editEnabled,
				notes: editNotes.length > 0 ? editNotes : null
			});
			patterns = patterns.map((p) => (p.id === updated.id ? updated : p));
			editingId = null;
		} catch (err) {
			editError = err instanceof ApiError ? err.message : String(err);
		} finally {
			editSubmitting = false;
		}
	}

	let toggleErrors = $state<Record<string, string>>({});

	async function toggleEnabled(p: VolatileLinePattern): Promise<void> {
		const previous = p.enabled;
		const next = !previous;
		patterns = patterns.map((row) => (row.id === p.id ? { ...row, enabled: next } : row));
		if (toggleErrors[p.id]) {
			const cleaned = { ...toggleErrors };
			delete cleaned[p.id];
			toggleErrors = cleaned;
		}
		try {
			const updated = await patchVolatileLine(p.id, { enabled: next });
			patterns = patterns.map((row) => (row.id === updated.id ? updated : row));
		} catch (err) {
			patterns = patterns.map((row) => (row.id === p.id ? { ...row, enabled: previous } : row));
			toggleErrors = {
				...toggleErrors,
				[p.id]: err instanceof ApiError ? err.message : String(err)
			};
		}
	}

	let deleteErrors = $state<Record<string, string>>({});
	let deletingId = $state<string | null>(null);
	let confirmDeleteId = $state<string | null>(null);

	function beginDeleteConfirm(p: VolatileLinePattern): void {
		confirmDeleteId = p.id;
		if (deleteErrors[p.id]) {
			const cleaned = { ...deleteErrors };
			delete cleaned[p.id];
			deleteErrors = cleaned;
		}
		if (editingId === p.id) editingId = null;
	}

	function cancelDeleteConfirm(): void {
		confirmDeleteId = null;
	}

	async function performDelete(p: VolatileLinePattern): Promise<void> {
		deletingId = p.id;
		try {
			await deleteVolatileLine(p.id);
			patterns = patterns.filter((row) => row.id !== p.id);
			confirmDeleteId = null;
		} catch (err) {
			if (err instanceof ApiError && err.status === 404) {
				patterns = patterns.filter((row) => row.id !== p.id);
				confirmDeleteId = null;
			} else {
				deleteErrors = {
					...deleteErrors,
					[p.id]: err instanceof ApiError ? err.message : String(err)
				};
			}
		} finally {
			deletingId = null;
		}
	}
</script>

<svelte:head>
	<title>Volatile lines — Prompts — mike</title>
</svelte:head>

<section
	class="flex flex-col gap-6 overflow-y-auto p-6"
	data-slot="volatile-lines-page"
	aria-label="Volatile-line registry"
>
	<PageIntro
		title="Volatile lines"
		description="Lines matching these patterns are stripped before the prompt class hash is computed."
		hint="Bytes forwarded upstream to Anthropic are unchanged."
		learnMoreHref="/help/glossary#volatile-lines"
	>
		{#snippet actions()}
			<Button variant="outline" size="sm" href={resolve('/prompts')}>
				<ArrowLeft class="size-3" aria-hidden="true" />
				Back to prompts
			</Button>
		{/snippet}
	</PageIntro>

	{#if listError}
		<LoadErrorBanner
			title="Couldn't load volatile-line patterns"
			detail={listError ?? undefined}
			onRetry={() => void refresh()}
		/>
	{/if}

	<SectionCard title="Volatile-line patterns" ariaLabel="Volatile-line patterns">
		{#snippet headerActions()}
			<span class="machine" data-slot="volatile-lines-count">{patterns.length}</span>
		{/snippet}

		<div class="vl-add-block" data-slot="volatile-lines-add">
			<p class="machine vl-subhead">Add pattern</p>
			<form class="vl-form" onsubmit={submitAdd}>
				<VolatileLineFields
					idPrefix="add"
					examples
					bind:name={formName}
					bind:pattern={formPattern}
					bind:blockIndex={formBlockIndex}
					bind:enabled={formEnabled}
					bind:notes={formNotes}
				/>

				{#if formError}
					<p class="vl-error" role="alert" data-slot="volatile-lines-add-error">{formError}</p>
				{/if}

				<div class="vl-actions">
					<Button type="submit" size="sm" disabled={!formCanSubmit}>
						{formSubmitting ? 'Adding…' : 'Add pattern'}
					</Button>
				</div>
			</form>
		</div>

		<div class="vl-divider" role="none"></div>

		<div class="vl-list-block" data-slot="volatile-lines-list-section">
			{#if !initialized && loading}
				<p class="machine" aria-busy="true" data-slot="volatile-lines-list-loading">
					Loading patterns
				</p>
			{:else if patterns.length === 0}
				<p class="machine" data-slot="volatile-lines-list-empty">No patterns registered</p>
			{:else}
				<div data-slot="volatile-lines-table-wrapper">
					<DataTable.Root label="Volatile-line patterns" columns={COLUMNS}>
						<tbody>
							{#each patterns as p (p.id)}
								{@const isEditing = editingId === p.id}
								<DataTable.Row data-slot="volatile-lines-row" data-pattern-id={p.id}>
									<DataTable.Cell>
										{p.name}
										{#if p.notes}
											<span class="vl-notes">{p.notes}</span>
										{/if}
									</DataTable.Cell>
									<DataTable.Cell mono>
										<code class="vl-code">{p.pattern}</code>
									</DataTable.Cell>
									<DataTable.Cell tone="quiet">
										{blockLabel(p.applies_to_block_index)}
									</DataTable.Cell>
									<DataTable.Cell>
										<Switch
											checked={p.enabled}
											onCheckedChange={() => void toggleEnabled(p)}
											aria-label={`toggle ${p.name}`}
										/>
										{#if toggleErrors[p.id]}
											<span class="vl-error" role="alert">{toggleErrors[p.id]}</span>
										{/if}
									</DataTable.Cell>
									<DataTable.Cell align="end">
										<div class="vl-row-actions">
											<Tooltip text={`Edit ${p.name}`}>
												{#snippet child({ props })}
													<Button
														{...props}
														variant="ghost"
														size="icon"
														class="size-6"
														onclick={() => beginEdit(p)}
														disabled={isEditing}
														aria-label={`edit ${p.name}`}
													>
														<Pencil class="size-3" aria-hidden="true" />
													</Button>
												{/snippet}
											</Tooltip>
											<Tooltip text={`Delete ${p.name}`}>
												{#snippet child({ props })}
													<Button
														{...props}
														variant="ghost"
														size="icon"
														class="size-6"
														onclick={() => beginDeleteConfirm(p)}
														disabled={confirmDeleteId === p.id}
														aria-label={`delete ${p.name}`}
													>
														<Trash2
															class="size-3 text-[var(--status-danger-fg)]"
															aria-hidden="true"
														/>
													</Button>
												{/snippet}
											</Tooltip>
										</div>
									</DataTable.Cell>
								</DataTable.Row>
								{#if confirmDeleteId === p.id}
									<tr>
										<td colspan="5" class="vl-expand">
											<div class="vl-confirm" data-slot="volatile-lines-delete-confirm">
												<p>
													Delete pattern <span class="font-mono">{p.name}</span>? Matching lines
													stop being stripped from the prompt class hash.
												</p>
												{#if deleteErrors[p.id]}
													<p class="vl-error" role="alert">delete failed: {deleteErrors[p.id]}</p>
												{/if}
												<div class="vl-actions">
													<Button
														type="button"
														variant="outline"
														size="sm"
														onclick={cancelDeleteConfirm}
														disabled={deletingId === p.id}
													>
														Cancel
													</Button>
													<Button
														type="button"
														variant="destructive"
														size="sm"
														onclick={() => void performDelete(p)}
														disabled={deletingId === p.id}
													>
														{deletingId === p.id ? 'Deleting…' : 'Confirm delete'}
													</Button>
												</div>
											</div>
										</td>
									</tr>
								{/if}
								{#if isEditing}
									<tr>
										<td colspan="5" class="vl-expand">
											<form
												class="vl-form vl-edit"
												onsubmit={submitEdit}
												data-slot="volatile-lines-edit-form"
											>
												<VolatileLineFields
													idPrefix="edit"
													bind:name={editName}
													bind:pattern={editPattern}
													bind:blockIndex={editBlockIndex}
													bind:enabled={editEnabled}
													bind:notes={editNotes}
												/>
												{#if editError}
													<p class="vl-error" role="alert">{editError}</p>
												{/if}
												<div class="vl-actions">
													<Button type="button" variant="outline" size="sm" onclick={cancelEdit}>
														Cancel
													</Button>
													<Button type="submit" size="sm" disabled={editSubmitting}>
														{editSubmitting ? 'Saving…' : 'Save'}
													</Button>
												</div>
											</form>
										</td>
									</tr>
								{/if}
							{/each}
						</tbody>
					</DataTable.Root>
				</div>
			{/if}
		</div>
	</SectionCard>
</section>

<style>
	.vl-add-block,
	.vl-form {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}

	.vl-subhead {
		margin: 0;
		font-size: var(--text-xs);
		color: var(--text-2);
	}

	.vl-divider {
		height: 1px;
		margin-block: var(--space-4);
		background: var(--border-subtle);
	}

	.vl-actions,
	.vl-row-actions {
		display: flex;
		align-items: center;
		justify-content: flex-end;
		gap: var(--space-2);
	}

	.vl-code {
		display: block;
		white-space: pre-wrap;
		overflow-wrap: anywhere;
	}

	.vl-notes {
		display: block;
		font-size: var(--text-caption);
		color: var(--text-3);
		overflow-wrap: anywhere;
	}

	.vl-error {
		margin: 0;
		font-size: var(--text-label);
		color: var(--status-danger-fg);
		overflow-wrap: anywhere;
	}

	.vl-expand {
		padding: 0 0 var(--space-3);
	}

	.vl-edit {
		padding: var(--space-3);
		border: var(--hairline) solid var(--border-subtle);
	}

	/* A delete asks inside its row: the danger border says what is at stake, with no fill. */
	.vl-confirm {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
		padding: var(--space-3);
		border: var(--hairline) solid var(--status-danger-border);
	}

	.vl-confirm p {
		margin: 0;
		font-size: var(--text-xs);
	}
</style>
