<script lang="ts">
	import { Switch } from '$lib/components/ui/switch';
	import TitleHint from '$lib/components/shared/TitleHint.svelte';
	interface Props {
		name: string;
		label: string;
		description: string;
		/** Restart and roadmap notes: shown in the info tooltip, not as a line of the row. */
		hint?: string;
		enabled?: boolean;
		loading?: boolean;
		disabled?: boolean;
		error?: string | null;
		onToggle?: (value: boolean) => void;
	}

	let {
		name,
		label,
		description,
		hint,
		enabled = true,
		loading = false,
		disabled = false,
		error = null,
		onToggle
	}: Props = $props();

	let saved = $state(false);
	let wasSaving = false;
	$effect(() => {
		if (loading) saved = false;
		else if (wasSaving) saved = error === null;
		wasSaving = loading;
	});

	const errorId = $derived(`${name}-error`);

	function handleClick(): void {
		if (!loading && !disabled) {
			onToggle?.(!enabled);
		}
	}
</script>

<div
	class="cfg-toggle-row"
	aria-busy={loading}
	class:cfg-toggle-row--loading={loading}
	class:cfg-toggle-row--disabled={disabled && !loading}
	class:cfg-toggle-row--error={error !== null}
	role={error !== null ? 'alert' : undefined}
>
	<div class="cfg-toggle-body">
		<div class="cfg-toggle-label-row">
			<span class="cfg-toggle-name" class:cfg-toggle-name--off={!enabled}>{label}</span>
			{#if hint}
				<TitleHint text={hint} label="About {label}" size={13} />
			{/if}
		</div>

		{#if description !== ''}
			<p class="cfg-toggle-desc" class:cfg-toggle-desc--off={!enabled}>
				{description}
			</p>
		{/if}

		<p
			class="cfg-save-status"
			class:cfg-save-status--saved={saved}
			role="status"
			aria-live="polite"
		>
			{loading
				? 'Saving changes'
				: error !== null
					? 'Changes not saved'
					: saved
						? 'Changes saved'
						: ''}
		</p>

		{#if error !== null}
			<p class="cfg-toggle-error" id={errorId}>
				{error}
			</p>
		{/if}
	</div>

	<div class="cfg-toggle-control">
		<Switch
			bind:checked={() => enabled, () => handleClick()}
			aria-label="{name}: {description}"
			aria-describedby={error !== null ? errorId : undefined}
			disabled={loading || disabled}
		/>
	</div>
</div>

<style>
	.cfg-toggle-row {
		position: relative;
		display: flex;
		align-items: flex-start;
		gap: 16px;
		padding: 16px 20px;
		border-bottom: 1px solid var(--border-subtle);
		background: var(--surface-card);
		transition: background var(--dur-1) var(--ease-snap);
	}

	.cfg-toggle-row:last-child {
		border-bottom: none;
	}

	.cfg-toggle-row:hover {
		background: var(--surface-2);
	}

	.cfg-toggle-row--loading {
		pointer-events: none;
		cursor: not-allowed;
	}

	.cfg-toggle-row--disabled {
		pointer-events: none;
		cursor: not-allowed;
	}

	.cfg-toggle-row--error {
		background: var(--status-danger-bg);
	}

	.cfg-toggle-control {
		display: flex;
		align-items: center;
		flex-shrink: 0;
		padding-top: 2px;
	}

	.cfg-toggle-body {
		display: flex;
		flex-direction: column;
		gap: 4px;
		flex: 1 1 0;
		min-width: 0;
	}

	.cfg-toggle-label-row {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: 8px;
	}

	.cfg-toggle-name {
		font-family: inherit;
		font-size: 13px;
		font-weight: 600;
		color: var(--text-strong);
		min-width: 0;
		overflow-wrap: anywhere;
	}

	.cfg-toggle-name--off {
		color: var(--text-2);
	}

	.cfg-toggle-desc {
		margin: 0;
		font-family: inherit;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--text-2);
		line-height: 1.6;
		overflow-wrap: break-word;
		word-break: break-word;
	}

	.cfg-toggle-desc--off {
		color: var(--text-3);
	}

	.cfg-toggle-error {
		margin: 6px 0 0;
		font-family: inherit;
		font-size: max(12px, var(--text-floor, 0px));
		color: var(--status-danger-fg);
		line-height: 1.55;
		overflow-wrap: break-word;
		word-break: break-word;
	}

	/* Sits in the row's bottom padding, so a save never adds a line or moves the description. */
	.cfg-save-status {
		position: absolute;
		right: 20px;
		bottom: 2px;
		margin: 0;
		color: var(--text-3);
		font-size: var(--text-xs);
		font-family: var(--font-machine);
	}
	.cfg-save-status--saved {
		color: var(--status-success-fg);
	}
</style>
