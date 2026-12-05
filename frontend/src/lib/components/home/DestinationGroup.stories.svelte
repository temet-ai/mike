<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, within } from 'storybook/test';
	import DestinationGroup from './DestinationGroup.svelte';
	import DestinationCard from './DestinationCard.svelte';
	import { seamMarkersAction } from '$lib/actions/seamMarkers';
	import 'augmented-ui/augmented-ui.min.css';

	const { Story } = defineMeta({
		title: 'Home/DestinationGroup',
		component: DestinationGroup,
		tags: ['autodocs']
	});

	function measureGridEdges(grid: HTMLElement) {
		const cards = Array.from(grid.children) as HTMLElement[];
		const rects = cards.map((c) => c.getBoundingClientRect());

		cards.forEach((card, i) => {
			const r = rects[i]!;
			let hasLeft = false;
			let hasTop = false;
			let hasRight = false;
			let hasBottom = false;
			rects.forEach((o, j) => {
				if (j === i) return;
				const rowOverlap = o.top < r.bottom - 1 && r.top < o.bottom - 1;
				const colOverlap = o.left < r.right - 1 && r.left < o.right - 1;
				if (rowOverlap && Math.abs(o.right - r.left) < 1) hasLeft = true;
				if (rowOverlap && Math.abs(o.left - r.right) < 1) hasRight = true;
				if (colOverlap && Math.abs(o.bottom - r.top) < 1) hasTop = true;
				if (colOverlap && Math.abs(o.top - r.bottom) < 1) hasBottom = true;
			});
			card.toggleAttribute('data-edge-tl-free', !hasLeft && !hasTop);
			card.toggleAttribute('data-edge-br-free', !hasRight && !hasBottom);
		});
	}

	function gridEdgeAction(root: HTMLElement) {
		const grids = Array.from(root.querySelectorAll<HTMLElement>('.dg-grid'));
		const ro = new ResizeObserver(() => grids.forEach(measureGridEdges));
		grids.forEach((g) => {
			ro.observe(g);
			measureGridEdges(g);
		});
		return { destroy: () => ro.disconnect() };
	}
</script>

<Story
	name="Default"
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);

		for (const name of ['Overview', 'Levers', 'Insight', 'System'])
			await expect(canvas.getByRole('heading', { name })).toBeInTheDocument();
		await expect(canvas.queryAllByRole('link', { name: /^open/i })).toHaveLength(0);
		await expect(canvas.getByRole('link', { name: /^projects 14 projects$/i })).toHaveAttribute(
			'href',
			'/projects'
		);

		const panels = Array.from(canvasElement.querySelectorAll<HTMLElement>('.dg'));
		await expect(panels).toHaveLength(4);
		for (let i = 1; i < panels.length; i += 1) {
			const gap =
				panels[i]!.getBoundingClientRect().top - panels[i - 1]!.getBoundingClientRect().bottom;
			await expect(Math.abs(gap)).toBeLessThan(1);
		}
		await expect(canvasElement.querySelectorAll('.seam-marker')).toHaveLength(3);

		const insightCards = Array.from(panels[2]!.querySelectorAll<HTMLElement>('.dc'));
		await expect(insightCards).toHaveLength(3);
		await expect(insightCards[0]?.hasAttribute('data-edge-tl-free')).toBe(true);
		await expect(insightCards[2]?.hasAttribute('data-edge-br-free')).toBe(true);
		await expect(insightCards[1]?.hasAttribute('data-edge-tl-free')).toBe(false);
	}}
>
	{#snippet template()}
		<div class="map-preview">
			<div class="groups" use:gridEdgeAction use:seamMarkersAction>
				<DestinationGroup accent="overview" columns={2} title="Overview">
					<DestinationCard
						group="overview"
						tag="Projects"
						href="/projects"
						stat={{ value: '14', label: 'projects' }}
					/>
					<DestinationCard
						group="overview"
						tag="Sessions"
						href="/sessions"
						stat={{ value: '812', label: 'sessions stored' }}
						howItWorksHref="/help/guides/inspecting-requests"
					/>
				</DestinationGroup>

				<DestinationGroup accent="levers" columns={2} title="Levers">
					<DestinationCard
						group="levers"
						tag="Filters"
						href="/filter/workbench"
						stat={{ value: '9', label: 'filter rules on' }}
						howItWorksHref="/help/guides/filter-rules"
					/>
					<DestinationCard
						group="levers"
						tag="Steerers"
						href="/steerers"
						stat={{ value: '5', label: 'steerers' }}
						howItWorksHref="/help/guides/steering-concepts"
					/>
				</DestinationGroup>

				<DestinationGroup accent="insight" columns={3} title="Insight">
					<DestinationCard
						group="insight"
						tag="Prompts"
						href="/prompts"
						stat={{ value: '7', label: 'prompts' }}
						howItWorksHref="/help/guides/anomalies"
					/>
					<DestinationCard
						group="insight"
						tag="Agents"
						href="/agents"
						stat={{ value: '31', label: 'agents' }}
					/>
					<DestinationCard
						group="insight"
						tag="Tools"
						href="/tools"
						stat={{ value: '48', label: 'tool names seen' }}
					/>
				</DestinationGroup>

				<DestinationGroup accent="system" columns={2} title="System">
					<DestinationCard
						group="system"
						tag="Skills"
						href="/skills"
						stat={{ value: '27', label: 'skills waiting on you' }}
					/>
					<DestinationCard
						group="system"
						tag="Proposals"
						href="/proposals"
						stat={{ value: '3', label: 'proposals to decide' }}
					/>
				</DestinationGroup>
			</div>
		</div>
	{/snippet}
</Story>

<style>
	.map-preview {
		width: 1200px;
	}

	.groups {
		display: flex;
		flex-direction: column;
		gap: 0;
	}

	.groups > :global(.dg:not(:last-child)) {
		--aug-bl: 0px;
		--aug-br1: 0px;
		--aug-br2: 0px;
	}
	.groups > :global(.dg:not(:first-child)) {
		--aug-tl: 0px;
		--aug-tr1: 0px;
		--aug-tr2: 0px;
	}

	.groups :global(.dg-grid) {
		gap: 0;
	}
	.groups :global(.dc) {
		--aug-tl: 0px;
		--aug-br: 0px;
	}
	.groups :global(.dc[data-edge-tl-free]) {
		--aug-tl: var(--edge-tl);
	}
	.groups :global(.dc[data-edge-br-free]) {
		--aug-br: var(--edge-br);
	}

	.groups :global(.dc) {
		transition:
			transform 150ms ease-out,
			box-shadow 150ms ease-out;
	}
	.groups :global(.dc:hover) {
		transform: translateY(-2px);
	}
	.groups :global(.dc:hover) {
		z-index: 1;
		box-shadow: var(--shadow-md);
	}
</style>
