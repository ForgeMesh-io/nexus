from copy import deepcopy
from datetime import datetime, timezone
import json

import pytest

from scripts import integrate


HEAD, BASE = 'a' * 40, 'b' * 40
NOW = datetime(2026, 12, 12, 10, tzinfo=timezone.utc)
PATH = 'docs/vie-linux-loader.md'
REPO = 'ForgeMesh-io/vie'


@pytest.fixture
def case():
    return dict(
        repo=REPO, base=BASE, now=NOW,
        policy=dict(swarm='vie', paused=False, auto_merge_max_risk='low', protected_paths=['.github/**'],
                    required_passes={'low': 1}, maintainer_approval_from='medium', trusted_vote_from='high'),
        state=dict(version=1, clock='2026-12-12T09:59:00Z', paused=False),
        task=dict(id='VIE-0014', status='READY_TO_MERGE', claimant='alice',
                  submission=dict(author='alice', pr=7, head_sha=HEAD, violations=[], files=[PATH]),
                  votes={'bob': dict(sha=HEAD, verdict='pass', at='2026-12-12T09:55:00Z',
                                     evidence=f'https://github.com/{REPO}/pull/7#issuecomment-81')}),
        definition=dict(id='VIE-0014', swarm='vie', type='research', risk='low', execution='none', files=[PATH]),
        pr=dict(number=7, state='open', draft=False, mergeable=True, mergeable_state='clean', auto_merge=None,
                changed_files=1, user={'login': 'alice'}, head={'sha': HEAD}, base={'ref': 'main', 'sha': BASE}),
        files=[dict(filename=PATH, status='added', sha='c' * 40)],
        checks=dict(total_count=1, check_runs=[dict(name='Build and test (Windows, no GPU)', app={'id': 15368},
                                                   status='completed', conclusion='success', head_sha=HEAD,
                                                   check_suite={'id': 42}, id=9,
                                                   details_url=f'https://github.com/{REPO}/actions/runs/8/job/9')]),
    )


def test_ready_exact_head_only(case):
    assert integrate.eligible(**case)
    for section, changes in {
        'policy': [dict(paused=True), dict(auto_merge_max_risk='none'), dict(protected_paths=['docs/**']),
                   dict(required_passes={'low': 2}), dict(maintainer_approval_from='low')],
        'state': [dict(paused=True), dict(clock='2026-12-12T08:00:00Z'), dict(clock='2026-12-12T11:00:00Z')],
        'task': [dict(status='VALIDATING'), dict(votes={}), dict(votes={'Alice': case['task']['votes']['bob']}),
                 dict(votes={'bob': dict(sha=BASE, verdict='pass', evidence='https://example.org/old')}),
                 dict(submission={**case['task']['submission'], 'violations': [PATH]})],
        'definition': [dict(risk='medium'), dict(execution='container'), dict(files=['docs/**'])],
        'pr': [dict(changed_files=2), dict(mergeable_state='blocked'), dict(head={'sha': BASE}),
               dict(base={'ref': 'main', 'sha': HEAD}), dict(draft=True), dict(user={'login': 'mallory'})],
        'checks': [dict(total_count=0, check_runs=[]), dict(total_count=2)],
    }.items():
        for change in changes:
            altered = deepcopy(case)
            altered[section].update(change)
            assert not integrate.eligible(**altered), (section, change)


@pytest.mark.parametrize('change', [dict(conclusion='skipped'), dict(conclusion='failure'), dict(app={'id': 2}),
                                     dict(head_sha=BASE), dict(status='queued'), dict(name='unrelated')])
def test_ci_must_pass_for_this_commit(case, change):
    case['checks']['check_runs'][0].update(change)
    assert not integrate.eligible(**case)


def test_paths_cannot_be_authorized_by_a_task_alone(case):
    for path in ['.github/workflows/ci.yml', 'docs/KEY_CEREMONY.md', 'docs/vie-elsewhere.md', '../' + PATH]:
        case['files'][0]['filename'] = path
        case['definition']['files'] = case['task']['submission']['files'] = [path]
        assert not integrate.eligible(**case)
    case['files'] = [dict(filename=PATH, status='renamed', previous_filename='.github/CODEOWNERS')]
    case['definition']['files'] = case['task']['submission']['files'] = [PATH]
    assert not integrate.eligible(**case)


def test_nexus_only_integrates_reports_and_rejects_mixed_changes(case):
    case['repo'] = 'ForgeMesh-io/nexus'
    case['definition']['swarm'] = case['policy']['swarm'] = 'nexus'
    case['definition']['id'] = case['task']['id'] = 'NX-0010'
    case['checks']['check_runs'][0]['name'] = 'test'
    for path, accepted in [('docs/reports/compatibility.md', True), ('docs/INSTALL-CLIENT.md', False),
                           ('docs/reports/../KEY_CEREMONY.md', False), ('docs/reports/AGENTS.md', False)]:
        case['files'][0]['filename'] = path
        case['definition']['files'] = case['task']['submission']['files'] = [path]
        assert integrate.eligible(**case) is accepted
        case['files'].append(dict(filename='.github/workflows/ci.yml', status='modified'))
        assert not integrate.eligible(**case)
        case['files'].pop()


@pytest.mark.parametrize('stop', ['base', 'journal', 'tree', 'mode', 'behind', 'wrong-pr', 'wrong-actor',
                                  'old-head', 'edited', 'external', 'wrong-ci', 'wrong-suite', 'coauthor',
                                  'partial-history', 'unattributed', 'none'])
def test_integration_only_sends_one_exact_head_after_rechecking_both_refs(case, monkeypatch, stop):
    monkeypatch.setenv('GITHUB_REPOSITORY', REPO)
    monkeypatch.setenv('GITHUB_SHA', BASE)
    monkeypatch.setenv('GITHUB_REF', 'refs/heads/main')
    rev = 'd' * 40
    vote = case['task']['votes']['bob']
    if stop == 'external':
        vote['evidence'] = 'https://example.org/pull/7#issuecomment-81'
    case['state'].update(clock=datetime.now(timezone.utc).isoformat(), tasks={'VIE-0014': case['task']})
    responses = {
        f'contents/.forgemesh/policy.json?ref={BASE}': case['policy'],
        'git/ref/heads/forgemesh-state': {'object': {'sha': rev}},
        f'contents/state.json?ref={rev}': case['state'],
        f'contents/.forgemesh/tasks/VIE-0014.json?ref={BASE}': case['definition'],
        f'compare/{BASE}...{HEAD}?per_page=1': {
            'status': 'diverged' if stop == 'behind' else 'ahead', 'files': case['files'],
            'total_commits': 2 if stop == 'partial-history' else 1,
            'commits': [dict(author=None if stop == 'unattributed' else {'login': 'alice'}, committer={'login': 'alice'},
                             commit={'message': 'Report\n\nCo-authored-by: Bob' if stop == 'coauthor' else 'Report'})]},
        'issues/comments/81': dict(user={'login': 'mallory' if stop == 'wrong-actor' else 'bob'},
                                   html_url=vote['evidence'].replace('/7#', '/8#') if stop == 'wrong-pr' else vote['evidence'],
                                   body='Reviewed ' + (BASE if stop == 'old-head' else HEAD),
                                   updated_at='2026-12-12T09:56:00Z' if stop == 'edited' else '2026-12-12T09:54:00Z'),
        'actions/runs/8': dict(path='.github/workflows/other.yml' if stop == 'wrong-ci' else '.github/workflows/ci.yml',
                               event='pull_request', head_sha=HEAD, check_suite_id=7 if stop == 'wrong-suite' else 42,
                               conclusion='success'),
        f'commits/{HEAD}/check-runs?per_page=100': case['checks'],
        'pulls/7': case['pr'],
        f'git/trees/{HEAD}?recursive=1': {'truncated': stop == 'tree', 'tree': [
            dict(path=PATH, sha='c' * 40, mode='120000' if stop == 'mode' else '100644')]},
        'git/ref/heads/main': {'object': {'sha': HEAD if stop == 'base' else BASE}},
    }
    writes = []

    def request(command, timeout):
        path = command[2].removeprefix(f'repos/{REPO}/')
        if '-X' in command:
            writes.append((path, command[3:]))
            return b'{"merged":true}'
        if path == 'pulls/7' and stop == 'journal':
            responses['git/ref/heads/forgemesh-state']['object']['sha'] = HEAD
        return json.dumps(responses[path]).encode()

    monkeypatch.setattr(integrate.subprocess, 'check_output', request)
    if stop in ('journal', 'base'):
        with pytest.raises(SystemExit, match='changed'):
            integrate.main()
    else:
        integrate.main()
    assert writes == ([('pulls/7/merge', ['-X', 'PUT', '-f', f'sha={HEAD}', '-f', 'merge_method=merge'])]
                      if stop == 'none' else [])
