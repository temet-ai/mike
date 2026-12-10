import {
	House,
	Layers,
	Filter,
	Radar,
	ShieldCheck,
	LineChart,
	BookText,
	Users,
	Wrench,
	Activity,
	Cpu,
	Boxes,
	ArrowDownWideNarrow,
	ScanText,
	ScanSearch,
	Plug,
	Settings,
	HelpCircle,
	Network,
	FolderGit2,
	BrainCircuit,
	MessagesSquare,
	Bot,
	Scale,
	ListChecks,
	Sparkles,
	BellRing,
	Hammer,
	DatabaseZap,
	Server
} from '@lucide/svelte';
import { BookOpen, FilePen, ListTodo } from '@lucide/svelte';
import type { Component } from 'svelte';

export type IconComponent = Component<{
	size?: number | string;
	class?: string;
	'aria-hidden'?: 'true' | boolean;
}>;

export type NavHref =
	| '/'
	| '/projects'
	| '/sessions'
	| '/filter/workbench'
	| '/steering'
	| '/steerers'
	| '/analysis'
	| '/sessions/improvement'
	| '/sessions/improvement/guard'
	| '/sessions/labelling'
	| '/sessions/labelling/accuracy'
	| '/prompts'
	| '/agents'
	| '/fleet'
	| '/comms'
	| '/threads'
	| '/tools'
	| '/code-findings'
	| '/diagnostics/agent-dispatches'
	| '/diagnostics/prompt-cache'
	| '/memory'
	| '/skills'
	| '/proposals'
	| '/diagnostics/memory'
	| '/wright'
	| '/machines'
	| '/settings'
	| '/settings/steering'
	| '/settings/workers'
	| '/settings/assistants'
	| '/settings/embedding'
	| '/settings/reranker'
	| '/settings/flagging'
	| '/settings/integrations'
	| '/help';

export interface NavItem {
	label: string;
	href: NavHref;
	icon: IconComponent;
	hint: string;
	indent?: boolean;
}

export interface NavGroup {
	caption: string;
	accent: 'overview' | 'levers' | 'insight' | 'system';
	items: NavItem[];
}

export const NAV: NavGroup[] = [
	{
		caption: 'Overview',
		accent: 'overview',
		items: [
			{ label: 'Home', href: '/', icon: House, hint: 'Overview and active sessions' },
			{
				label: 'Projects',
				href: '/projects',
				icon: FolderGit2,
				hint: 'Every codebase or workspace captured on the wire'
			},
			{
				label: 'Sessions',
				href: '/sessions',
				icon: Layers,
				hint: 'Everything captured, grouped by project'
			},
			{
				label: 'What the judge did',
				href: '/sessions/improvement',
				icon: Sparkles,
				hint: 'Lessons and nudges its labels drove',
				indent: true
			},
			{
				label: 'Guard nudges',
				href: '/sessions/improvement/guard',
				icon: BellRing,
				hint: 'Notes added and wakes sent',
				indent: true
			},
			{
				label: 'Judge',
				href: '/sessions/labelling',
				icon: Scale,
				hint: 'Turn and session labels, their accuracy and cost',
				indent: true
			},
			{
				label: 'Judge accuracy',
				href: '/sessions/labelling/accuracy',
				icon: ListChecks,
				hint: 'Precision and recall per run',
				indent: true
			},
			{
				label: 'Comms',
				href: '/comms',
				icon: MessagesSquare,
				hint: 'Every mailbox thread across every session and project'
			},
			{
				label: 'Threads',
				href: '/threads',
				icon: ListTodo,
				hint: 'Each project’s work: state, criteria, history, sessions'
			}
		]
	},
	{
		caption: 'Levers',
		accent: 'levers',
		items: [
			{
				label: 'Filters',
				href: '/filter/workbench',
				icon: Filter,
				hint: 'Rewrite outbound system prompts before they reach Anthropic'
			},
			{
				label: 'Steering Monitor',
				href: '/steering',
				icon: Radar,
				hint: 'Live fires and suppressions across all sessions'
			},
			{
				label: 'Steerers',
				href: '/steerers',
				icon: ShieldCheck,
				hint: 'Roster, enrolments, prompts and configuration'
			}
		]
	},
	{
		caption: 'Insight',
		accent: 'insight',
		items: [
			{
				label: 'Flagged responses',
				href: '/analysis',
				icon: LineChart,
				hint: 'Unbacked claims, blame-shifting and avoided work'
			},
			{
				label: 'Prompts',
				href: '/prompts',
				icon: BookText,
				hint: 'Captured system text, by composition'
			},
			{
				label: 'Agents',
				href: '/agents',
				icon: Users,
				hint: 'Every delegate seen across captured work'
			},
			{
				label: 'Fleet',
				href: '/fleet',
				icon: Network,
				hint: 'Canvas of sessions and the messages between them'
			},
			{
				label: 'Tools',
				href: '/tools',
				icon: Wrench,
				hint: 'Every call made, by project and name; errors marked'
			},
			{
				label: 'Code findings',
				href: '/code-findings',
				icon: ScanSearch,
				hint: 'Rules that fire, who is told, and what gets fixed'
			},
			{
				label: 'Agent dispatches',
				href: '/diagnostics/agent-dispatches',
				icon: Users,
				hint: 'Spawns made through the Task call, across sessions',
				indent: true
			},
			{
				label: 'Prompt cache',
				href: '/diagnostics/prompt-cache',
				icon: DatabaseZap,
				hint: 'Requests that rewrote what they should have read, and why',
				indent: true
			}
		]
	},
	{
		caption: 'System',
		accent: 'system',
		items: [
			{
				label: 'Wright',
				href: '/wright',
				icon: Hammer,
				hint: 'Faults in mike, their causes and fixes, and a chat'
			},
			{
				label: 'Memory',
				href: '/memory',
				icon: BrainCircuit,
				hint: 'Promotions, archives and restores of your lessons'
			},
			{
				label: 'Skills',
				href: '/skills',
				icon: BookOpen,
				hint: 'Written from lessons, with your say over each'
			},
			{
				label: 'Proposals',
				href: '/proposals',
				icon: FilePen,
				hint: 'Lessons for a rule or agent file, to accept or decline'
			},
			{
				label: 'Memory diagnostics',
				href: '/diagnostics/memory',
				icon: Activity,
				hint: 'RSS, store byte budget, eviction pressure'
			},
			{
				label: 'Machines',
				href: '/machines',
				icon: Server,
				hint: 'Each machine running mike, its build and what it can run'
			},
			{
				label: 'Settings',
				href: '/settings',
				icon: Settings,
				hint: 'Switches for every mike feature'
			},
			{
				label: 'Steering',
				href: '/settings/steering',
				icon: Radar,
				hint: 'Models, thresholds, sub-judges and decision points',
				indent: true
			},
			{
				label: 'Workers',
				href: '/settings/workers',
				icon: Cpu,
				hint: 'Lesson worker, harvester, retention sweep, DB resync',
				indent: true
			},
			{
				label: 'Assistants',
				href: '/settings/assistants',
				icon: Bot,
				hint: 'Prompt rewriting: model, what it can read, budget',
				indent: true
			},
			{
				label: 'Embedding',
				href: '/settings/embedding',
				icon: Boxes,
				hint: 'Model and endpoint behind memory recall',
				indent: true
			},
			{
				label: 'Reranker',
				href: '/settings/reranker',
				icon: ArrowDownWideNarrow,
				hint: 'Model, endpoint, search ranking, overnight tuning',
				indent: true
			},
			{
				label: 'Flagging',
				href: '/settings/flagging',
				icon: ScanText,
				hint: 'Unbacked claims and avoided work, with a live correction',
				indent: true
			},
			{
				label: 'Integrations',
				href: '/settings/integrations',
				icon: Plug,
				hint: 'OpenRouter account, balance and traffic per model',
				indent: true
			},
			{ label: 'Help', href: '/help', icon: HelpCircle, hint: 'Docs, glossary, and guides' }
		]
	}
];
