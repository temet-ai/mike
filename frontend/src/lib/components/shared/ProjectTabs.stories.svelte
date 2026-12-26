<script module lang="ts">
	import { defineMeta } from '@storybook/addon-svelte-csf';
	import { expect, userEvent, waitFor, within } from 'storybook/test';
	import PageIntro from './PageIntro.svelte';
	import ProjectTabs, { type ProjectTab } from './ProjectTabs.svelte';

	const NAMES = ['storefront', 'billing-service', 'harbour', 'tide-tables', 'release-notes'];

	/** More projects than fit beside the content of one. */
	const PROJECTS: ProjectTab[] = Array.from({ length: 30 }, (_, i) => ({
		uuid: `project-${i + 1}`,
		path: `/Users/sam/code/${NAMES[i % NAMES.length]}-${i + 1}`,
		note: `${(i % 4) + 1} waiting on you`
	}));
	const LAST = PROJECTS[PROJECTS.length - 1]!;

	/** The first two projects have more content than a window holds, every other one a little. */
	const LONG = [PROJECTS[0]!.uuid, PROJECTS[1]!.uuid];
	const itemsOf = (uuid: string): number => (LONG.includes(uuid) ? 24 : 3);

	let selected = $state(LAST.uuid);
	const project = $derived(PROJECTS.find((p) => p.uuid === selected)!);

	const box = (el: Element): DOMRect => el.getBoundingClientRect();

	/** The list ends with the content or before it, and the chosen project's row is on screen. */
	async function expectFits(canvasElement: HTMLElement): Promise<void> {
		const canvas = within(canvasElement);
		await waitFor(() => {
			const list = box(canvas.getByRole('tablist', { name: 'Projects' }));
			const row = box(canvas.getByRole('tab', { selected: true }));
			const lastItem = canvas.getByRole('tabpanel').lastElementChild!;
			expect(list.bottom).toBeLessThanOrEqual(box(lastItem).bottom + 1);
			expect(list.bottom).toBeLessThanOrEqual(window.innerHeight);
			expect(row.top).toBeGreaterThanOrEqual(list.top);
			expect(row.bottom).toBeLessThanOrEqual(list.bottom);
		});
	}

	const { Story } = defineMeta({
		title: 'Shared/ProjectTabs',
		component: ProjectTabs,
		tags: ['autodocs'],
		parameters: { layout: 'fullscreen' }
	});
</script>

<Story
	name="Default"
	tags={['interactive']}
	loaders={[
		async () => {
			selected = LAST.uuid;
			return {};
		}
	]}
	play={async ({ canvasElement }) => {
		const canvas = within(canvasElement);
		await expect(canvas.getByRole('tab', { selected: true })).toHaveTextContent('release-notes-30');
		await expectFits(canvasElement);
		const list = canvas.getByRole('tablist', { name: 'Projects' });
		await expect(list.scrollHeight).toBeGreaterThan(list.clientHeight);

		await userEvent.click(canvas.getByRole('tab', { name: /storefront-1 / }));
		await expect(
			await canvas.findByRole('heading', { level: 2, name: 'storefront-1' })
		).toBeInTheDocument();
		await expectFits(canvasElement);

		// Chosen from far down one long project, the next one starts at its top.
		window.scrollTo(0, document.documentElement.scrollHeight);
		await waitFor(() => expect(box(canvas.getByRole('tabpanel')).top).toBeLessThan(0));
		await userEvent.click(canvas.getByRole('tab', { name: /billing-service-2 / }));
		await expect(
			await canvas.findByRole('heading', { level: 2, name: 'billing-service-2' })
		).toBeInTheDocument();
		await expect(box(canvas.getByRole('tabpanel')).top).toBeGreaterThanOrEqual(0);
		await expectFits(canvasElement);

		await userEvent.keyboard('{End}');
		await expect(
			await canvas.findByRole('heading', { level: 2, name: 'release-notes-30' })
		).toBeInTheDocument();
		await expectFits(canvasElement);
	}}
>
	{#snippet template()}
		<section class="flex flex-col gap-5 bg-[var(--surface-bg)] p-6" aria-label="Proposals">
			<PageIntro
				title="Proposals"
				level="h1"
				description="What each project has waiting for you."
			/>
			<ProjectTabs projects={PROJECTS} {selected} onSelect={(uuid) => (selected = uuid)}>
				<PageIntro title={project.path.split('/').at(-1)!} description={project.path} />
				{#each { length: itemsOf(selected) } as _, i (i)}
					<p class="border border-[var(--border-default)] bg-[var(--surface-card)] p-6">
						Item {i + 1} of {itemsOf(selected)}
					</p>
				{/each}
			</ProjectTabs>
		</section>
	{/snippet}
</Story>
