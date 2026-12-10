export const REPO_BASE = 'https://github.com/temet-ai/mike';

export const INSTALLED_SETUP_DOC_HREF = '/help/docs/installed-setup';
export const CONNECTIONS_DOC_HREF = '/help/docs/connections-and-privacy';
export const RECOVERY_DOC_HREF = '/help/docs/recovery-and-maintenance';

export interface ExternalDoc {
	label: string;
	href: string;
	description: string;
	group: 'project' | 'anthropic';
	internal?: boolean;
}

export const EXTERNAL_DOCS: ExternalDoc[] = [
	{
		label: 'Installed setup',
		href: INSTALLED_SETUP_DOC_HREF,
		description: 'Configure a copy, choose persistence, first capture',
		group: 'project',
		internal: true
	},
	{
		label: 'Configuration and import',
		href: '/help/docs/configuration-and-import',
		description: 'Private configuration, dotenv import, live settings',
		group: 'project',
		internal: true
	},
	{
		label: 'Connections and privacy',
		href: CONNECTIONS_DOC_HREF,
		description: 'Wrapper, proxy, MCP, browser and trust boundaries',
		group: 'project',
		internal: true
	},
	{
		label: 'Recovery and maintenance',
		href: RECOVERY_DOC_HREF,
		description: 'Troubleshoot capture, restart, protect history',
		group: 'project',
		internal: true
	},
	{
		label: 'Threads',
		href: '/help/docs/threads',
		description: 'State, acceptance criteria, history and editing',
		group: 'project',
		internal: true
	},
	{
		label: 'Decisions',
		href: '/help/docs/decisions',
		description: 'The switch, modes, track record and pre-check',
		group: 'project',
		internal: true
	},
	{
		label: 'State and machines',
		href: '/help/docs/state-and-machines',
		description: 'What a session holds, each machine, project locations',
		group: 'project',
		internal: true
	},
	{
		label: 'Anthropic API docs',
		href: 'https://docs.anthropic.com/',
		description: 'API reference for the upstream Anthropic service.',
		group: 'anthropic'
	},
	{
		label: 'Claude Code overview',
		href: 'https://docs.claude.com/en/docs/claude-code/overview',
		description: 'Getting-started for the Claude Code CLI.',
		group: 'anthropic'
	}
];

export const PROJECT_DOCS: ExternalDoc[] = EXTERNAL_DOCS.filter((d) => d.group === 'project');

export const ANTHROPIC_DOCS: ExternalDoc[] = EXTERNAL_DOCS.filter((d) => d.group === 'anthropic');
