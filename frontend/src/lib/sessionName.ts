import { shortSessionId } from './format';
import { promptHeadline } from './sessionPrompt';

/** The fields of a session that name it; a session list row, a summary and a palette hit all carry them. */
export interface SessionNameSource {
	id: string;
	title?: string | null;
	cwd?: string | null;
	project?: string | null;
	/** The first prompt, when the caller has it; an untitled session is then named from it before its folder. */
	originating_operator_prompt?: string | null;
}

/**
 * Folders that name no one: the warm pool runs every session in ".../warm/cwd", and a worktree
 * is often ".../worktrees/default".
 */
const GENERIC_FOLDERS: ReadonlySet<string> = new Set(['cwd', 'default']);

/** A project key that is a machine or a mike instance, not a folder: "machine:<uuid>", "mike:<uuid>". */
const KEYED_PROJECT_RE = /^(machine|mike):/;

/** The last folder of a path: "/mnt/data/projects/temet/kit/ask-kit" gives "ask-kit". */
export function folderName(path: string | null | undefined): string | null {
	if (!path) return null;
	return path.split('/').filter(Boolean).pop() ?? null;
}

function nameFromFolder(path: string | null | undefined): string | null {
	if (!path || KEYED_PROJECT_RE.test(path)) return null;
	const folder = folderName(path);
	return folder !== null && !GENERIC_FOLDERS.has(folder) ? folder : null;
}

/** A title never shows its Markdown heading marker: "# Plain writing" reads "Plain writing". */
function cleanTitle(title: string | null | undefined): string {
	return (title ?? '').replace(/^\s*#{1,6}\s+/, '').trim();
}

/**
 * What a session is called everywhere: its title, else its first prompt's headline (a skill start reads "<skill> skill"), else the folder it ran in (cwd), else its
 * project's folder, else the short id. Generic folders ("cwd", "default") and keyed projects
 * ("machine:<uuid>") name nothing and are skipped. The palette, the session page, the flow
 * header and the lists all read it here, so one session never has two names.
 */
export function sessionDisplayName(session: SessionNameSource): string {
	return (
		cleanTitle(session.title) ||
		promptHeadline(session.originating_operator_prompt) ||
		nameFromFolder(session.cwd) ||
		nameFromFolder(session.project) ||
		shortSessionId(session.id)
	);
}

/** Where a session ran: its cwd, else its project path (never a "machine:<uuid>" key). */
export function sessionWhere(session: Pick<SessionNameSource, 'cwd' | 'project'>): string | null {
	if (session.cwd) return session.cwd;
	return session.project && !KEYED_PROJECT_RE.test(session.project) ? session.project : null;
}
