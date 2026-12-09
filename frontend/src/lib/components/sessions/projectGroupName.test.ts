import { describe, expect, it } from 'vitest';
import { isPseudoProjectPath, projectGroupName } from './projectGroupName';

describe('projectGroupName', () => {
	it('names this machine, another machine, a named mike project and a folder', () => {
		expect(projectGroupName('machine:90da35a7-760c', null, '90da35a7-760c')).toBe('This machine');
		expect(projectGroupName('machine:3c997988-11ae', null, '90da35a7-760c')).toBe(
			'Machine 3c997988'
		);
		expect(projectGroupName('mike:703afe7d-60d3', 'temet-herdr', null)).toBe('temet-herdr');
		expect(projectGroupName('/mnt/data/projects', null, null)).toBe('projects');
	});
	it('spots the pseudo paths', () => {
		expect(isPseudoProjectPath('machine:x')).toBe(true);
		expect(isPseudoProjectPath('/mnt/x')).toBe(false);
	});
});
