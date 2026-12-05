import { describe, expect, it } from 'vitest';
import { folderName, sessionDisplayName, sessionWhere } from './sessionName';

const ID = '60800169-da67-4ad2-bfa0-441859027378';

describe('sessionDisplayName', () => {
	it('prefers the title', () => {
		expect(sessionDisplayName({ id: ID, title: 'Fix it', cwd: '/a/b' })).toBe('Fix it');
	});
	it('falls back to the folder of the cwd, then the project, then the short id', () => {
		expect(sessionDisplayName({ id: ID, title: null, cwd: '/mnt/temet/kit/ask-kit' })).toBe(
			'ask-kit'
		);
		expect(sessionDisplayName({ id: ID, cwd: null, project: '/mnt/projects/' })).toBe('projects');
		expect(sessionDisplayName({ id: ID })).toBe('60800169');
	});
	it('skips the warm pool\'s generic "cwd" folder and a machine: key', () => {
		const warm = '/home/unit/.local/state/ask-kit/code/proj/warm/cwd';
		expect(sessionDisplayName({ id: ID, cwd: warm, project: 'machine:90da35a7-760c' })).toBe(
			'60800169'
		);
		expect(sessionDisplayName({ id: ID, cwd: warm, project: '/mnt/projects/temet-work' })).toBe(
			'temet-work'
		);
		expect(sessionDisplayName({ id: ID, cwd: '/x/y/default', project: 'mike:703afe7d' })).toBe(
			'60800169'
		);
	});
	it('drops a Markdown heading marker from a title', () => {
		expect(sessionDisplayName({ id: ID, title: '# Plain writing' })).toBe('Plain writing');
	});
	it('names an untitled session from its prompt before its folder', () => {
		const skill = 'Base directory for this skill: /x/skills/plain-writing\n\n# Plain writing';
		expect(
			sessionDisplayName({ id: ID, cwd: '/a/temet-proxy', originating_operator_prompt: skill })
		).toBe('plain-writing skill');
		expect(
			sessionDisplayName({ id: ID, title: 'Fix it', originating_operator_prompt: skill })
		).toBe('Fix it');
		expect(sessionDisplayName({ id: ID, cwd: '/a/b', originating_operator_prompt: '' })).toBe('b');
	});
	it('treats an empty title as none', () => {
		expect(sessionDisplayName({ id: ID, title: '', cwd: '/x/y' })).toBe('y');
	});
});

describe('folderName and sessionWhere', () => {
	it('reads the last folder', () => {
		expect(folderName('/a/b/')).toBe('b');
		expect(folderName('')).toBeNull();
	});
	it('prefers the cwd', () => {
		expect(sessionWhere({ cwd: '/a', project: '/b' })).toBe('/a');
		expect(sessionWhere({ cwd: null, project: '/b' })).toBe('/b');
		expect(sessionWhere({ cwd: null, project: 'machine:90da' })).toBeNull();
	});
});
