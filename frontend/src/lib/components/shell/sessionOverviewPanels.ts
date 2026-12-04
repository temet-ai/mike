/**
 * Which of the two panels fed by the session's tool-use fetch the overview shows.
 * They show while the fetch loads and on its error (so the failure and a retry are
 * visible), and once settled only when they have something to list.
 */
export function topGridPanels(input: {
	loading: boolean;
	error: string | null;
	changedFiles: number;
	agentGroups: number;
}): { files: boolean; agents: boolean } {
	const pending = input.loading || input.error !== null;
	return {
		files: pending || input.changedFiles > 0,
		agents: pending || input.agentGroups > 0
	};
}
