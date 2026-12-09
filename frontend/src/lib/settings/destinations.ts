import {
	Settings,
	Radar,
	Cpu,
	Bot,
	Boxes,
	ScanText,
	Plug,
	History,
	ListChecks,
	ArrowDownWideNarrow,
	Library
} from '@lucide/svelte';

export const SETTINGS_DESTINATIONS = [
	{ href: '/settings', label: 'General', icon: Settings },
	{ href: '/settings/steering', label: 'Steering', icon: Radar },
	{ href: '/settings/workers', label: 'Workers', icon: Cpu },
	{ href: '/settings/assistants', label: 'Assistants', icon: Bot },
	{ href: '/settings/embedding', label: 'Embedding', icon: Boxes },
	{ href: '/settings/knowledge', label: 'Knowledge', icon: Library },
	{ href: '/settings/reranker', label: 'Reranker', icon: ArrowDownWideNarrow },
	{ href: '/settings/flagging', label: 'Flagging', icon: ScanText },
	{ href: '/settings/integrations', label: 'Integrations', icon: Plug },
	{ href: '/settings/setup', label: 'Setup', icon: ListChecks },
	{ href: '/settings/history', label: 'History', icon: History }
] as const;

/** What a settings tab holds, for the tabs the sidebar navigation has no line for. */
export const SETTINGS_HINTS: Readonly<Record<string, string>> = {
	'/settings/knowledge': 'Which tables are embedded for search and recall',
	'/settings/setup': 'Each setup step and what was found on this machine',
	'/settings/history': 'Every change, with the value before and after'
};
