import type { ResolvedPathname } from '$app/types';
import { NO_PROJECT_PATH, projectNames } from '$lib/projectNames.svelte';

export interface ConversationItem {
	projectPath: string | null;
	sessionHref: ResolvedPathname;
	sessionTitle: string;
}

export interface Conversation<T> {
	href: ResolvedPathname;
	title: string;
	items: T[];
}

export interface ProjectGroup<T> {
	/** Null when the items are in no project. */
	projectPath: string | null;
	count: number;
	conversations: Conversation<T>[];
}

/**
 * Projects by name ("No project" last), then the conversations inside each in the order their
 * first item appears, items kept in input order. Callers sort by an immutable time first. A group
 * is a project, not a name: two projects with one name are two groups.
 */
export function groupByProjectAndConversation<T extends ConversationItem>(
	items: readonly T[]
): ProjectGroup<T>[] {
	const projects = new Map<string | null, ProjectGroup<T>>();
	for (const item of items) {
		const path = item.projectPath === NO_PROJECT_PATH ? null : item.projectPath;
		let project = projects.get(path);
		if (!project) {
			project = { projectPath: path, count: 0, conversations: [] };
			projects.set(path, project);
		}
		project.count += 1;
		let conversation = project.conversations.find((c) => c.href === item.sessionHref);
		if (!conversation) {
			conversation = { href: item.sessionHref, title: item.sessionTitle, items: [] };
			project.conversations.push(conversation);
		}
		conversation.items.push(item);
	}
	return [...projects.values()].sort((a, b) => projectNames.compare(a.projectPath, b.projectPath));
}
