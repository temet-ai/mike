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

		await expect(canvas.getByRole('heading', { name: 'Insight' })).toBeInTheDocument();
		await expect(canvas.getByRole('heading', { name: 'Levers' })).toBeInTheDocument();
		await expect(canvas.getByRole('heading', { name: 'System' })).toBeInTheDocument();
		await expect(canvas.getAllByRole('link', { name: /open/i })).toHaveLength(15);

		const panels = canvasElement.querySelectorAll<HTMLElement>('.dg');
		await expect(panels).toHaveLength(3);
		const [insightEl, leversEl, systemEl] = panels;
		if (!insightEl || !leversEl || !systemEl) throw new Error('expected 3 .dg panels');
		const insightRect = insightEl.getBoundingClientRect();
		const leversRect = leversEl.getBoundingClientRect();
		const systemRect = systemEl.getBoundingClientRect();
		await expect(Math.abs(leversRect.top - insightRect.bottom)).toBeLessThan(1);
		await expect(Math.abs(systemRect.top - leversRect.bottom)).toBeLessThan(1);
		await expect(canvasElement.querySelectorAll('.seam-marker')).toHaveLength(2);

		const insightCards = Array.from(insightEl.querySelectorAll<HTMLElement>('.dc'));
		await expect(insightCards).toHaveLength(7);
		const firstW = insightCards[0]!.getBoundingClientRect().width;
		const lastW = insightCards[6]!.getBoundingClientRect().width;
		await expect(lastW).toBeGreaterThan(firstW * 1.5);
		await expect(insightCards[0]?.hasAttribute('data-edge-tl-free')).toBe(true);
		await expect(insightCards[6]?.hasAttribute('data-edge-br-free')).toBe(true);
		await expect(insightCards[1]?.hasAttribute('data-edge-tl-free')).toBe(false);
	}}
>
	{#snippet template()}
		<div class="map-preview">
			<div class="groups" use:gridEdgeAction use:seamMarkersAction>
				<DestinationGroup accent="insight" columns={4} title="Insight">
					<DestinationCard
						group="insight"
						tag="Sessions"
						openHref="/sessions"
						stat={{ value: '812', label: 'sessions stored' }}
						howItWorksHref="/help/guides/inspecting-requests"
					/>
					<DestinationCard group="insight" tag="Analysis" openHref="/analysis" />
					<DestinationCard
						group="insight"
						tag="Prompts"
						openHref="/prompts"
						howItWorksHref="/help/guides/anomalies"
					/>
					<DestinationCard group="insight" tag="Agents" openHref="/agents" />
					<DestinationCard group="insight" tag="Tools" openHref="/tools" />
					<DestinationCard group="insight" tag="Diagnostics" openHref="/diagnostics" />
					<DestinationCard group="insight" tag="Projects" openHref="/projects" />
				</DestinationGroup>

				<DestinationGroup accent="levers" columns={4} title="Levers">
					<DestinationCard
						group="levers"
						tag="Filters"
						openHref="/filter/workbench"
						howItWorksHref="/help/guides/filter-rules"
					/>
					<DestinationCard
						group="levers"
						tag="Steering"
						openHref="/steering"
						howItWorksHref="/help/guides/steering-concepts"
					/>
					<DestinationCard group="levers" tag="Steerer monitor" openHref="/steerers" />
					<DestinationCard group="levers" tag="Fleet" openHref="/fleet" />
				</DestinationGroup>

				<DestinationGroup accent="system" columns={4} title="System">
					<DestinationCard group="system" tag="Memory" openHref="/memory" />
					<DestinationCard
						group="system"
						tag="Skills"
						openHref="/skills"
						stat={{ value: '27', label: 'skills waiting on you' }}
					/>
					<DestinationCard group="system" tag="Settings" openHref="/settings" />
					<DestinationCard group="system" tag="Help" openHref="/help" />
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
