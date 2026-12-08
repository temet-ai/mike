import json
import os
from pathlib import Path
import socket
import tempfile
import unittest
from unittest.mock import patch
import uuid

from knowledge.machine import default_state_dir, machine_identity, name_from_mike


def no_name():
    return None


class MachineIdentityTests(unittest.TestCase):
    def test_state_dir_uses_xdg_state_home_when_set(self):
        self.assertEqual(default_state_dir({'XDG_STATE_HOME': '/xdg'}, '/home/u'), Path('/xdg/mike'))

    def test_state_dir_falls_back_to_home_when_xdg_is_unset_or_empty(self):
        expected = Path('/home/u/.local/state/mike')
        self.assertEqual(default_state_dir({}, '/home/u'), expected)
        self.assertEqual(default_state_dir({'XDG_STATE_HOME': ''}, '/home/u'), expected)

    def test_state_dir_reads_the_process_environment_by_default(self):
        with patch.dict('os.environ', {'XDG_STATE_HOME': '/from-env'}):
            self.assertEqual(default_state_dir(), Path('/from-env/mike'))
        with patch.dict('os.environ', {'HOME': '/from-home'}, clear=True):
            self.assertEqual(default_state_dir(), Path('/from-home/.local/state/mike'))

    def test_identity_is_created_in_the_default_directory_with_only_the_uuid_and_reused(self):
        with tempfile.TemporaryDirectory() as directory:
            with patch.dict('os.environ', {'XDG_STATE_HOME': directory}):
                first = machine_identity(name_lookup=lambda: 'from-mike')
                second = machine_identity(name_lookup=lambda: 'from-mike')
            self.assertEqual(first, second)
            stored = json.loads((Path(directory) / 'mike' / 'machine.json').read_text())
            self.assertEqual(stored, {'machine_uuid': first['machine_uuid']})
            self.assertEqual(str(uuid.UUID(first['machine_uuid'])), first['machine_uuid'])

    def test_name_comes_from_mike_then_the_old_file_then_the_hostname(self):
        with tempfile.TemporaryDirectory() as directory:
            state = Path(directory)
            (state / 'machine.json').write_text('{"machine_uuid": "u-1", "machine_name": "old-name"}')
            self.assertEqual(machine_identity(state, lambda: 'from-mike'),
                             {'machine_uuid': 'u-1', 'machine_name': 'from-mike'})
            self.assertEqual(machine_identity(state, no_name)['machine_name'], 'old-name')
            (state / 'machine.json').write_text('{"machine_uuid": "u-1"}')
            self.assertEqual(machine_identity(state, no_name)['machine_name'], socket.gethostname())

    def test_identity_never_touches_the_legacy_knowledge_directory(self):
        with tempfile.TemporaryDirectory() as directory:
            legacy = Path(directory) / 'mike-knowledge'
            legacy.mkdir()
            (legacy / 'machine.json').write_text('{"machine_uuid": "legacy", "machine_name": "old"}')
            with patch.dict('os.environ', {'XDG_STATE_HOME': directory}):
                identity = machine_identity(name_lookup=no_name)
            self.assertNotEqual(identity['machine_uuid'], 'legacy')
            self.assertEqual(json.loads((legacy / 'machine.json').read_text())['machine_uuid'], 'legacy')


class NameFromMikeTests(unittest.TestCase):
    def stub(self, directory, body):
        path = Path(directory) / 'mike'
        path.write_text('#!/bin/sh\n' + body)
        os.chmod(path, 0o755)
        return str(path)

    def test_reads_the_name_from_machine_show(self):
        with tempfile.TemporaryDirectory() as directory:
            mike = self.stub(directory, '[ "$*" = "machine show --self --json" ] || exit 2\n'
                                        'echo \'{"machine_uuid": "u-1", "name": "omit", "up": true}\'\n')
            self.assertEqual(name_from_mike(mike), 'omit')

    def test_no_name_when_mike_fails_prints_no_json_or_is_missing(self):
        with tempfile.TemporaryDirectory() as directory:
            self.assertIsNone(name_from_mike(self.stub(directory, 'exit 1\n')))
            self.assertIsNone(name_from_mike(self.stub(directory, 'echo not json\n')))
            self.assertIsNone(name_from_mike(self.stub(directory, 'echo \'{"name": ""}\'\n')))
            self.assertIsNone(name_from_mike(str(Path(directory) / 'absent')))


if __name__ == '__main__':
    unittest.main()
