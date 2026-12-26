<!--
@component
Every skill mike has written or would write into each project, its state and evidence, and the
project's choice of whether mike may ship skills on its own. See
artifacts/2026-10-14/learned-skills-ui/design.md.
-->
<script lang="ts">
	import { goto, invalidateAll } from '$app/navigation';
	import { resolve } from '$app/paths';
	import PageIntro from '$lib/components/shared/PageIntro.svelte';
	import LoadErrorBanner from '$lib/components/shared/LoadErrorBanner.svelte';
	import EmptyStateOnboarding from '$lib/components/shared/EmptyStateOnboarding.svelte';
	import ProjectTabs from '$lib/components/shared/ProjectTabs.svelte';
	import SkillModeControl from '$lib/components/skills/SkillModeControl.svelte';
	import SkillFolderRow from '$lib/components/skills/SkillFolderRow.svelte';
	import ListOrderSelect from '$lib/components/shared/ListOrderSelect.svelte';
	import { chanceFor, sortQuery } from '$lib/suggestedOrder';
	import type { ListOrder } from '$lib/suggestedOrder';
	import { setSkillMode, type SkillMode, type SkillProject } from '$lib/api/skills';
	import { projectNames } from '$lib/projectNames.svelte';
	import type { SkillsPageData } from './+page';

	const { data }: { data: SkillsPageData } = $props();

	const project = $derived(data.projects?.find((p) => p.project_uuid === data.selected) ?? null);

	function go(uuid: string, order: ListOrder): void {
		const sort = sortQuery(order);
		void goto(resolve(`/skills?project=${encodeURIComponent(uuid)}${sort ? `&${sort}` : ''}`), {
			reset: false
		});
	}

	function choose(uuid: string): void {
		go(uuid, data.order);
	}

	async function saveMode(mode: SkillMode): Promise<void> {
		if (!data.selected) return;
		await setSkillMode(data.selected, mode);
		await invalidateAll();
	}

	function modeWord(mode: SkillMode): string {
		return mode === 'ask' ? 'asks first' : 'ships when reviewed';
	}

	function projectNote(p: SkillProject): string {
		const waiting = p.waiting > 0 ? `, ${p.waiting} waiting on you` : '';
		return `${p.shipped} of ${p.skill_cap} shipped, ${modeWord(p.mode)}${waiting}`;
	}
</script>

<svelte:head>
	<title>Skills — mike</title>
</svelte:head>

<section class="sk" aria-label="Skills">
	<PageIntro
		title="Skills"
		level="h1"
		description="mike turns the lessons it learns into Claude Code skills and writes them into your project folders under .claude/skills. In a project set to ask first, nothing is written until you approve it here."
	/>

	{#if data.projectsError}
		<LoadErrorBanner
			title="Could not load the projects"
			detail={data.projectsError}
			onRetry={() => void invalidateAll()}
		/>
	{:else if !data.projects || data.projects.length === 0}
		<EmptyStateOnboarding
			headline="No learned skills yet"
			body="A skill is drafted once a project has two or more accepted lessons on the same topic."
			command={null}
			confirmation="Drafts appear here as soon as they are written, before anything reaches your project."
		/>
	{:else}
		<ProjectTabs
			projects={data.projects.map((p) => ({
				uuid: p.project_uuid,
				path: p.project_path,
				note: projectNote(p)
			}))}
			selected={data.selected}
			onSelect={choose}
		>
			{#if project}
				<PageIntro
					title={projectNames.name(project.project_path)}
					level="h2"
					description={projectNames.place(project.project_path) ?? undefined}
				/>
				{#key project.project_uuid}
					<SkillModeControl
						mode={data.skills?.mode ?? project.mode}
						projectName={projectNames.name(project.project_path)}
						onChange={saveMode}
					/>
				{/key}
				{#if data.skillsError}
					<LoadErrorBanner
						title="Could not load this project's skills"
						detail={data.skillsError}
						onRetry={() => void invalidateAll()}
					/>
				{:else if data.skills}
					<ListOrderSelect
						order={data.order}
						onChange={(order) => go(project.project_uuid, order)}
					/>
					<div class="sk-rows">
						{#each data.skills.skills as skill (skill.folder)}
							<SkillFolderRow
								{skill}
								showChance={data.order === 'suggested'}
								chance={skill.needs_you
									? chanceFor(data.skills.suggested_accept, skill.draft_id)
									: null}
							/>
						{/each}
					</div>
				{/if}
			{/if}
		</ProjectTabs>
	{/if}
</section>

<style>
	.sk {
		display: flex;
		flex-direction: column;
		gap: var(--space-5);
		max-width: 1600px;
		padding: var(--space-5) var(--space-6) var(--space-8);
	}
	.sk-rows {
		display: flex;
		flex-direction: column;
		gap: var(--space-3);
	}
</style>
