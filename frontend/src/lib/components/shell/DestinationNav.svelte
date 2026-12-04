<script lang="ts">
	import { page } from '$app/state';
	import { resolveStatic } from '$lib/resolveHref';
	import { ChevronsLeft } from '@lucide/svelte';
	import Tooltip from '$lib/components/shared/Tooltip.svelte';
	import { toggleSessionsCollapsed } from '$lib/stores/shellState.svelte';
	import { NAV, type NavGroup, type NavHref } from './destinationNav';

	let { showCollapse = true, onNavigate }: { showCollapse?: boolean; onNavigate?: () => void } =
		$props();

	const SHAPE: Record<NavGroup['accent'], string | undefined> = {
		overview: 'tl-clip',
		levers: undefined,
		insight: undefined,
		system: 'bl-clip'
	};

	const currentPath = $derived(page.url.pathname);

	const ALL_HREFS = NAV.flatMap((g) => g.items.map((i) => i.href));

	const REVIEW = /^\/sessions\/labelling\/accuracy\/[^/]+\/review(\/|$)/;

	function isActive(href: NavHref): boolean {
		if (REVIEW.test(currentPath)) return href === '/sessions/labelling/accuracy';
		if (href === '/') {
			return currentPath === '/';
		}
		if (currentPath === href) {
			return true;
		}
		if (!currentPath.startsWith(href + '/')) {
			return false;
		}
		return !ALL_HREFS.some(
			(other) =>
				other !== href &&
				other.length > href.length &&
				(currentPath === other || currentPath.startsWith(other + '/'))
		);
	}

	function isAncestor(href: NavHref): boolean {
		return href !== '/' && !isActive(href) && currentPath.startsWith(href + '/');
	}
</script>

<nav class="dn col" class:dn--drawer={!showCollapse} aria-label="Destinations">
	<div class="col-body dn-body">
		{#each NAV as group (group.caption)}
			<div class="dn-group" data-accent={group.accent} data-augmented-ui={SHAPE[group.accent]}>
				<div class="dn-caption">{group.caption}</div>
				<ul class="dn-list" role="list">
					{#each group.items as item (item.href)}
						{@const active = isActive(item.href)}
						{@const ancestor = isAncestor(item.href)}
						<li>
							<Tooltip text={item.hint} placement="right">
								{#snippet child({ props })}
									<a
										{...props}
										href={resolveStatic(item.href)}
										class="dn-item"
										class:dn-item--active={active}
										class:dn-item--ancestor={ancestor}
										class:dn-item--indent={item.indent}
										data-augmented-ui="br-clip border"
										aria-current={active ? 'page' : undefined}
										onclick={onNavigate}
									>
										<span class="dn-item-icon" aria-hidden="true">
											<item.icon size={15} aria-hidden="true" />
										</span>
										<span class="dn-item-label">{item.label}</span>
									</a>
								{/snippet}
							</Tooltip>
						</li>
					{/each}
				</ul>
			</div>
		{/each}
	</div>

	{#if showCollapse}
		<div class="col-foot">
			<Tooltip text="Collapse the navigation column">
				{#snippet child({ props })}
					<button
						{...props}
						type="button"
						class="col-foot__btn"
						aria-label="Collapse navigation column"
						onclick={toggleSessionsCollapsed}
					>
						<ChevronsLeft size={14} aria-hidden="true" />
					</button>
				{/snippet}
			</Tooltip>
		</div>
	{/if}
</nav>

<style>
	.dn {
		background: var(--surface-sidebar);
	}
	.dn.dn--drawer {
		position: static;
		min-height: 0;
		max-height: none;
		border: 0;
	}
	.dn--drawer .dn-item {
		min-height: var(--control-h-lg);
	}

	.col-foot {
		border-top: 0;
		background: transparent;
	}

	.dn-body {
		display: flex;
		flex-direction: column;
		padding: var(--space-2, 8px) 0 var(--space-3, 12px);
		flex: 1 1 auto;
		min-height: 0;
		overflow-y: auto;
	}

	.dn-group {
		display: flex;
		flex-direction: column;
		--edge: var(--edge-md);
		--edge-pad: calc(var(--edge) + var(--space-1, 4px));
		--aug-tl: var(--edge);
		--aug-bl: var(--edge);
		padding: var(--edge-pad) 0 var(--space-3, 12px);
		background: linear-gradient(105deg, var(--acc-dim), transparent 18%);
	}
	.dn-group:last-child {
		flex: 1 1 auto;
	}
	.dn-group[data-accent='overview'] {
		--acc: var(--status-success-fg);
		--acc-dim: var(--status-success-bg);
		--acc-border: var(--status-success-border);
	}
	.dn-group[data-accent='levers'] {
		--acc: var(--status-danger-fg);
		--acc-dim: var(--status-danger-bg);
		--acc-border: var(--status-danger-border);
	}
	.dn-group[data-accent='insight'] {
		--acc: var(--data-teal-fg);
		--acc-dim: var(--data-teal-bg);
		--acc-border: var(--data-teal-border);
	}
	.dn-group[data-accent='system'] {
		--acc: var(--status-info-fg);
		--acc-dim: var(--status-info-bg);
		--acc-border: var(--status-info-border);
	}

	.dn-caption {
		padding: 0 var(--edge-pad) var(--space-2) var(--edge-pad);
		font-family: var(--font-machine);
		font-size: var(--text-xs, 11px);
		font-weight: var(--weight-medium, 500);
		letter-spacing: var(--track-machine, 0.08em);
		text-transform: uppercase;
		color: var(--acc, var(--text-3));
	}

	.dn-group {
		animation: dn-group-in var(--dur-2) var(--ease-io) both;
	}
	@keyframes dn-group-in {
		from {
			opacity: 0;
			transform: translateX(calc(-1 * var(--space-3)));
		}
		to {
			opacity: 1;
			transform: translateX(0);
		}
	}

	.dn-list {
		list-style: none;
		margin: 0;
		padding: 0;
		display: flex;
		flex-direction: column;
	}

	.dn-item {
		--aug-br: var(--edge-sm);
		--aug-border-all: var(--hairline);
		--aug-border-left: 2px;
		--aug-border-bg: transparent;
		position: relative;
		display: flex;
		align-items: center;
		gap: var(--space-2, 8px);
		min-height: var(--control-h);
		padding: var(--space-2) var(--edge-pad);
		text-decoration: none;
		color: var(--text-2);
		transition:
			color var(--dur-1) ease,
			background var(--dur-1) ease;
	}
	.dn-item:hover {
		color: var(--text-strong);
	}
	.dn-item:focus-visible {
		outline: none;
		box-shadow: inset 0 0 0 2px var(--ring);
	}

	.dn-item--active,
	.dn-item--active:hover {
		color: var(--funk-cyan);
		background:
			linear-gradient(0deg, var(--funk-cyan-dim), var(--funk-cyan-dim)), var(--surface-sidebar);
		text-shadow: var(--glow-cyan);
		--aug-br: var(--edge-sm);
		--aug-border-all: 1px;
		--aug-border-left: 2px;
		--aug-border-bg: var(--funk-cyan-border);
	}
	.dn-item--ancestor {
		color: var(--acc);
	}
	.dn-item--ancestor .dn-item-icon {
		color: var(--acc);
	}

	.dn-item--active .dn-item-icon {
		color: var(--funk-cyan);
	}
	.dn-item--indent {
		padding-left: var(--space-6);
	}

	.dn-item-icon {
		flex-shrink: 0;
		display: inline-flex;
		align-items: center;
		justify-content: center;
		width: var(--space-4, 16px);
		color: var(--text-3);
		transition: color var(--dur-1) ease;
	}
	.dn-item:hover .dn-item-icon {
		color: var(--text-strong);
	}

	.dn-item-label {
		font-size: var(--text-sm, 12px);
		font-weight: 500;
		overflow-wrap: anywhere;
		min-width: 0;
	}
</style>
