import { FEATURE_COPY } from './featureCopy';

/** Pipeline stages whose name differs from the feature that switches them. */
const STAGE_FEATURE: Record<string, string> = {
	self_identity: 'self_identity_reminder',
	git_read_hint: 'client_serves_git_read_hint',
	proxy_tools: 'client_serves_proxy_tools',
	filter: 'client_serves_prompt_shaping',
	mod_lessons: 'mod_lesson_delivery'
};

/** A pipeline stage as /settings names its feature; a stage with no feature reads as plain words. */
export function stageLabel(stage: string): string {
	const label = FEATURE_COPY[STAGE_FEATURE[stage] ?? stage]?.label;
	if (label) return label;
	const words = stage.replaceAll('_', ' ');
	return words.charAt(0).toUpperCase() + words.slice(1);
}
