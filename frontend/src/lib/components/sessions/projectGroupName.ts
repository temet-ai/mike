/** A machine's own pseudo-project path is `machine:<uuid>`; mike's named projects are `mike:<uuid>`. */
export function isPseudoProjectPath(path: string): boolean {
	return path.startsWith('machine:') || path.startsWith('mike:');
}

/**
 * What a project group is called on the Sessions list: the custom name when the project has one,
 * "This machine" or "Machine <first eight>" for a machine's own project, else the last folder.
 */
export function projectGroupName(
	path: string,
	customName: string | null | undefined,
	thisMachineUuid: string | null
): string {
	const custom = customName?.trim();
	if (custom) return custom;
	if (path.startsWith('machine:')) {
		const uuid = path.slice('machine:'.length);
		return thisMachineUuid !== null && uuid === thisMachineUuid
			? 'This machine'
			: `Machine ${uuid.slice(0, 8)}`;
	}
	if (path.startsWith('mike:')) return `Project ${path.slice('mike:'.length, 'mike:'.length + 8)}`;
	return path.split('/').filter(Boolean).pop() ?? path;
}
