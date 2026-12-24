<!--
@component
One band of ActionEffectTable: what the action is (a lesson's rule or a directive's text), the
project it's for, and its effect. `kind` never renders as a bare word — the caller
composes `label` to already say what it is.
-->
<script lang="ts">
	import EffectVerdict from './EffectVerdict.svelte';
	import type { ActionEffectItem } from '$lib/api/improvement';
	import { projectNames } from '$lib/projectNames.svelte';

	interface Props {
		action: ActionEffectItem;
	}

	const { action }: Props = $props();
</script>

<div class="band-body aer" data-slot="action-effect-row">
	<div class="band-hd-wrap aer-hd">
		<a class="aer-link" href={action.href}>{action.label}</a>
		<span class="band-hd__meta">
			{action.projectPath === null ? 'every project' : projectNames.label(action.projectPath)}
		</span>
	</div>
	<EffectVerdict effect={action.effect} />
</div>

<style>
	.aer {
		display: flex;
		flex-direction: column;
		gap: var(--space-2);
	}
	.aer-hd {
		display: flex;
		flex-wrap: wrap;
		align-items: baseline;
		gap: var(--space-2);
	}
	.aer-link {
		font-size: var(--text-sm);
		font-weight: var(--weight-medium);
		color: var(--text-1);
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	.aer-link:focus-visible {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: 2px;
	}
</style>
