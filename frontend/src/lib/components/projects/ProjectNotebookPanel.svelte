<script lang="ts">
	import SectionCard from '$lib/components/detail/SectionCard.svelte';
	import ProjectNotebook from './ProjectNotebook.svelte';

	interface Props {
		projectPath: string;
	}

	const { projectPath }: Props = $props();
</script>

<div data-slot="project-notebook-panel">
	<SectionCard
		title="Notebook"
		collapsible
		sectionKey={`project:${projectPath}:notebook`}
		defaultCollapsed
		titleTooltip="Findings, tasks, questions and decisions this project's sessions wrote down."
	>
		<ProjectNotebook {projectPath} />
	</SectionCard>
</div>
