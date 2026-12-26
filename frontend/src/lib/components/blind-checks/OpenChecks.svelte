<script lang="ts">
	import type { OpenBlindCheck } from '$lib/api/blindChecks';
	import Part from '$lib/components/decisions/Part.svelte';
	import {
		DataTable,
		DataTableCell,
		DataTableRow,
		type DataTableColumn
	} from '$lib/components/ui/data-table';
	import { formatMoment } from '$lib/decisions/format';
	import { checkHref } from './links';

	/** The checks that wait for an answer, in the order they were sent. */
	interface Props {
		checks: OpenBlindCheck[];
		labelOf: (point: string) => string;
	}

	const { checks, labelOf }: Props = $props();

	const projects = $derived(checks.some((check) => check.session.project !== null));
	const columns = $derived<DataTableColumn[]>([
		{ key: 'check', label: 'Check', width: '100px' },
		{ key: 'point', label: 'Point', width: '220px' },
		{ key: 'session', label: 'Session' },
		...(projects ? [{ key: 'project', label: 'Project', width: '150px' }] : []),
		{ key: 'drawn', label: 'Drawn', width: '150px' },
		{ key: 'closes', label: 'Closes', width: '150px' }
	]);
</script>

<div class="checks">
	<Part
		title="Open checks"
		help="Drawn and not answered yet. A reply counts for 7 days after the draw."
		flush
	>
		<DataTable label="Open checks" {columns}>
			<tbody>
				{#each checks as check (check.key)}
					<DataTableRow class="checks__row">
						<DataTableCell>
							<a href={checkHref(check.key)} aria-label="Blind check {check.number}">
								{check.number}
							</a>
						</DataTableCell>
						<DataTableCell>{check.label ?? labelOf(check.point)}</DataTableCell>
						<DataTableCell>{check.session.name}</DataTableCell>
						{#if projects}<DataTableCell>{check.session.project ?? ''}</DataTableCell>{/if}
						<DataTableCell>{formatMoment(check.drawn_at)}</DataTableCell>
						<DataTableCell>{formatMoment(check.closes_at)}</DataTableCell>
					</DataTableRow>
				{/each}
			</tbody>
		</DataTable>
	</Part>
</div>

<style>
	.checks {
		--dt-edge-x: var(--space-4);
	}
	.checks :global(.checks__row) {
		position: relative;
	}
	.checks :global(tr:last-child > td) {
		border-bottom: 0;
	}
	a {
		color: var(--interactive-active-fg);
		text-decoration: none;
	}
	/* The link covers its row, so a click anywhere, a middle click and "copy link" all reach it. */
	a::after {
		content: '';
		position: absolute;
		inset: 0;
	}
	a:hover {
		text-decoration: underline;
		text-underline-offset: 2px;
	}
	a:focus-visible {
		outline: none;
	}
	a:focus-visible::after {
		outline: 2px solid var(--interactive-focus-ring);
		outline-offset: -2px;
	}
</style>
