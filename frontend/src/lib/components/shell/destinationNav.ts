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
	DatabaseZap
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
			{ label: 'Home', href: '/', icon: House, hint: 'Home — overview + active sessions' },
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
				hint: 'All captured sessions, grouped by project'
			},
			{
				label: 'What the judge did',
				href: '/sessions/improvement',
				icon: Sparkles,
				hint: 'The lessons, nudges and directives the judge’s labels drove, what waits for you, and whether corrections are falling',
				indent: true
			},
			{
				label: 'Guard nudges',
				href: '/sessions/improvement/guard',
				icon: BellRing,
				hint: 'Every note the guard added or wake it sent, one panel per question, with your right or wrong on each',
				indent: true
			},
			{
				label: 'Judge',
				href: '/sessions/labelling',
				icon: Scale,
				hint: 'How the judge labels your turns and sessions, how accurate it is, what it costs',
				indent: true
			},
			{
				label: 'Judge accuracy',
				href: '/sessions/labelling/accuracy',
				icon: ListChecks,
				hint: 'Accuracy runs, run by run',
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
				hint: 'The work each project has under way: state, acceptance criteria, history and sessions'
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
				hint: 'Live steering monitor — cross-session steerer activity'
			},
			{
				label: 'Steerers',
				href: '/steerers',
				icon: ShieldCheck,
				hint: 'Manage steerers, enrolments, and configuration'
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
				hint: 'Responses flagged for unbacked claims, blame-shifting, and avoided work'
			},
			{
				label: 'Prompts',
				href: '/prompts',
				icon: BookText,
				hint: 'Captured system-prompt compositions'
			},
			{
				label: 'Agents',
				href: '/agents',
				icon: Users,
				hint: 'Claude agents observed in captured sessions'
			},
			{
				label: 'Fleet',
				href: '/fleet',
				icon: Network,
				hint: 'Session fleet canvas — captured sessions and the messages linking them'
			},
			{
				label: 'Tools',
				href: '/tools',
				icon: Wrench,
				hint: 'Cross-session tool-call feed — every tool use captured, filterable by name and project, errors marked inline'
			},
			{
				label: 'Code findings',
				href: '/code-findings',
				icon: ScanSearch,
				hint: 'Which code rules fire, whether sessions are told, and whether they fix what they are told'
			},
			{
				label: 'Agent dispatches',
				href: '/diagnostics/agent-dispatches',
				icon: Users,
				hint: 'Cross-session list of sub-agent spawns (Task tool calls)',
				indent: true
			},
			{
				label: 'Prompt cache',
				href: '/diagnostics/prompt-cache',
				icon: DatabaseZap,
				hint: 'Requests that rewrote prompt cache they should have read, and what changed the prompt',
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
				hint: 'What is wrong in mike now and before, what Wright did about it, and a conversation with it'
			},
			{
				label: 'Memory',
				href: '/memory',
				icon: BrainCircuit,
				hint: 'What memory consolidation has done to your lessons — promotions, archives, and restores'
			},
			{
				label: 'Skills',
				href: '/skills',
				icon: BookOpen,
				hint: 'The skills mike writes into your projects from their lessons, and your say over them'
			},
			{
				label: 'Proposals',
				href: '/proposals',
				icon: FilePen,
				hint: 'Lessons that belong in a rule or an agent definition, for you to accept or decline'
			},
			{
				label: 'Memory diagnostics',
				href: '/diagnostics/memory',
				icon: Activity,
				hint: 'Memory diagnostics — RSS, store byte budget, eviction pressure'
			},
			{ label: 'Settings', href: '/settings', icon: Settings, hint: 'System feature toggles' },
			{
				label: 'Steering',
				href: '/settings/steering',
				icon: Radar,
				hint: 'Steerer fleet configuration — model, thresholds, sub-judges, decision points',
				indent: true
			},
			{
				label: 'Workers',
				href: '/settings/workers',
				icon: Cpu,
				hint: 'Background workers — lesson worker, harvester, retention sweep, DB resync',
				indent: true
			},
			{
				label: 'Assistants',
				href: '/settings/assistants',
				icon: Bot,
				hint: 'Prompt assistant — model, what it can read, budget',
				indent: true
			},
			{
				label: 'Embedding',
				href: '/settings/embedding',
				icon: Boxes,
				hint: 'Embedding model + endpoint for memory recall',
				indent: true
			},
			{
				label: 'Reranker',
				href: '/settings/reranker',
				icon: ArrowDownWideNarrow,
				hint: 'Reranker model, endpoint, search ranking and the overnight pass that tunes it',
				indent: true
			},
			{
				label: 'Flagging',
				href: '/settings/flagging',
				icon: ScanText,
				hint: 'Flags unbacked claims, blame-shifting, and avoided work in model responses; can inject a live correction',
				indent: true
			},
			{
				label: 'Integrations',
				href: '/settings/integrations',
				icon: Plug,
				hint: 'External services this app talks to — OpenRouter account, balance, and per-model traffic captured on the wire',
				indent: true
			},
			{ label: 'Help', href: '/help', icon: HelpCircle, hint: 'Docs, glossary, and guides' }
		]
	}
];
