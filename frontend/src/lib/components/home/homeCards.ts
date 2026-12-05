import type { NavHref } from '$lib/components/shell/destinationNav';
import { listProjects, listFilterRules, listPromptClasses, listToolUseFacets } from '$lib/api';
import { listAgents } from '$lib/api/agents';
import { listSteerers } from '$lib/api/steering';
import { getSkillProjects } from '$lib/api/skills';
import { getProposalProjects } from '$lib/api/proposals';
import { formatCount } from '$lib/time';

export interface HomeCard {
	href: NavHref;
	/** Said after the figure. */
	statLabel: string;
	how?:
		| '/help/guides/inspecting-requests'
		| '/help/guides/anomalies'
		| '/help/guides/filter-rules'
		| '/help/guides/steering-concepts';
	/** One cheap call for the figure; Sessions is read from the session list the page already holds. */
	load?: () => Promise<string>;
}

/**
 * The pages Home gives a card: only those with a figure worth showing. Names and groups come
 * from the sidebar's NAV, so the two read the same; the sidebar reaches every other page.
 */
export const HOME_CARDS: readonly HomeCard[] = [
	{
		href: '/projects',
		statLabel: 'projects',
		load: async () => formatCount((await listProjects()).length)
	},
	{ href: '/sessions', statLabel: 'sessions stored', how: '/help/guides/inspecting-requests' },
	{
		href: '/filter/workbench',
		statLabel: 'filter rules on',
		how: '/help/guides/filter-rules',
		load: async () => formatCount((await listFilterRules()).filter((r) => r.enabled).length)
	},
	{
		href: '/steerers',
		statLabel: 'steerers',
		how: '/help/guides/steering-concepts',
		load: async () => formatCount((await listSteerers()).length)
	},
	{
		href: '/prompts',
		statLabel: 'prompts',
		how: '/help/guides/anomalies',
		load: async () => formatCount((await listPromptClasses()).length)
	},
	{
		href: '/agents',
		statLabel: 'agents',
		load: async () => formatCount((await listAgents()).length)
	},
	{
		href: '/tools',
		statLabel: 'tool names seen',
		load: async () => formatCount((await listToolUseFacets()).tool_names.length)
	},
	{
		href: '/skills',
		statLabel: 'skills waiting on you',
		load: async () => formatCount((await getSkillProjects()).waiting)
	},
	{
		href: '/proposals',
		statLabel: 'proposals to decide',
		load: async () => formatCount((await getProposalProjects()).undecided)
	}
];
