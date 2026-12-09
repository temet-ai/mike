/**
 * The project page's address. The `[projectPath]` segment takes any project selector, and links
 * carry the project's uuid; a row that has no uuid yet falls back to its path, which the API
 * still resolves.
 */
export function projectHref(
	projectUuid: string | null | undefined,
	projectPath: string
): `projects/${string}` {
	return `projects/${encodeURIComponent(projectSelector(projectUuid, projectPath))}`;
}

/** The project's graph page, under its project page. */
export function projectGraphHref(
	projectUuid: string | null | undefined,
	projectPath: string
): `projects/${string}/graph` {
	return `${projectHref(projectUuid, projectPath)}/graph`;
}

/** What identifies a project in an API URL: its uuid, else its path. */
export function projectSelector(
	projectUuid: string | null | undefined,
	projectPath: string
): string {
	const uuid = projectUuid?.trim();
	return uuid ? uuid : projectPath;
}
