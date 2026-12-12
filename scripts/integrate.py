"""Integrate reviewed reports after coordination, without checking out PR code."""

import json
import os
import re
import subprocess
from datetime import datetime, timezone
from fnmatch import fnmatchcase


PROJECTS = {
    'ForgeMesh-io/nexus': ('test', {'NX-0010': 'docs/reports/nx-0006-timeline.md'}),
    'ForgeMesh-io/vie': ('Build and test (Windows, no GPU)', {
        'VIE-0013': 'docs/vie-windows-baseline.md',
        'VIE-0014': 'docs/vie-linux-loader.md',
        'VIE-0015': 'docs/vie-macos-feasibility.md',
    }),
}


def eligible(*, repo, base, now, policy, state, task, definition, pr, files, checks):
    check_name, allowed = PROJECTS[repo]
    age = (now - datetime.fromisoformat(state['clock'])).total_seconds()
    if (state['version'] != 1 or not 0 <= age < 3600 or state['paused'] is not False
            or policy['paused'] is not False or policy['auto_merge_max_risk'] != 'low'
            or policy['maintainer_approval_from'] == 'low' or policy['trusted_vote_from'] == 'low'
            or task['status'] != 'READY_TO_MERGE' or definition['id'] != task['id']
            or definition['swarm'] != policy['swarm'] or policy['swarm'] != repo.split('/')[1]
            or definition['risk'] != 'low' or definition['execution'] != 'none'
            or definition.get('validation', {}).get('commands')
            or definition['type'] not in ('documentation', 'research')):
        return False

    sub = task['submission']
    head = sub['head_sha']
    author = sub['author'].lower()
    if (not re.fullmatch('[0-9a-f]{40}', head) or pr['head']['sha'] != head
            or pr['base']['ref'] != 'main' or pr['base']['sha'] != base
            or pr['number'] != sub['pr'] or pr['user']['login'].lower() != author
            or task['claimant'].lower() != author or pr['state'] != 'open' or pr['draft'] is not False
            or pr['mergeable'] is not True or pr['mergeable_state'] != 'clean' or pr['auto_merge'] is not None
            or sub['violations'] != [] or pr['changed_files'] != 1 or len(files) != 1):
        return False
    path = files[0]['filename']
    if (files[0]['status'] not in ('added', 'modified') or 'previous_filename' in files[0]
            or task['id'] not in allowed or path != allowed[task['id']]
            or definition['files'] != [path] or sub['files'] != [path]
            or any(fnmatchcase(path, pattern) for pattern in policy['protected_paths'])):
        return False

    voters = {login.lower() for login, vote in task['votes'].items()
              if login.lower() != author and vote['sha'] == head and vote['verdict'] == 'pass' and vote['evidence']}
    if len(voters) != len(task['votes']) or len(voters) < max(1, policy['required_passes']['low']):
        return False
    runs = checks['check_runs']
    required = [r for r in runs if r['name'] == check_name]
    return (len(runs) == checks['total_count'] and len(required) == 1
            and required[0]['app']['id'] == 15368 and required[0]['head_sha'] == head
            and required[0]['status'] == 'completed' and required[0]['conclusion'] == 'success')


def protected_base(api, repo, base):
    rules = api('rules/branches/main')
    if not {'deletion', 'non_fast_forward'} <= {rule['type'] for rule in rules}:
        return False
    reviews = [rule['parameters'] for rule in rules if rule['type'] == 'pull_request']
    if not any(r['require_code_owner_review'] is True and r['dismiss_stale_reviews_on_push'] is True
               for r in reviews):
        return False
    checks = [rule['parameters'] for rule in rules if rule['type'] == 'required_status_checks']
    if not any(r['strict_required_status_checks_policy'] is True and check['context'] == PROJECTS[repo][0]
               and check['integration_id'] == 15368 for r in checks for check in r['required_status_checks']):
        return False
    return api(f'codeowners/errors?ref={base}')['errors'] == []


def verified_sources(api, repo, task, pr, comparison, checks):
    sub = task['submission']
    head = sub['head_sha']
    # A net single-file diff can hide unrelated changes in earlier commits.
    if comparison['total_commits'] != 1 or len(comparison['commits']) != 1:
        return False
    commit = comparison['commits'][0]
    if (commit['sha'] != head or [p['sha'] for p in commit['parents']] != [pr['base']['sha']]
            or any((commit[role] or {}).get('login', '').lower() != sub['author'].lower()
                   for role in ('author', 'committer'))
            or re.search(r'(?im)^\s*co-authored-by\s*:', commit['commit']['message'])):
        return False

    url = f'https://github.com/{repo}'
    check = next(r for r in checks['check_runs'] if r['name'] == PROJECTS[repo][0])
    match = re.fullmatch(rf"{url}/actions/runs/([0-9]+)/job/{check['id']}", check['details_url'])
    if not match:
        return False
    run = api(f'actions/runs/{match[1]}')
    if (run['path'] != '.github/workflows/ci.yml' or run['event'] != 'pull_request'
            or run['head_repository']['id'] != pr['head']['repo']['id'] or run['head_branch'] != pr['head']['ref']
            or run['head_sha'] != head or run['check_suite_id'] != check['check_suite']['id']
            or run['conclusion'] != 'success'):
        return False

    for login, vote in task['votes'].items():
        match = re.fullmatch(rf"{url}/pull/{sub['pr']}#issuecomment-([0-9]+)", vote['evidence'])
        if not match:
            return False
        comment = api(f'issues/comments/{match[1]}')
        if (comment['html_url'] != vote['evidence'] or comment['user']['login'].lower() != login.lower()
                or not re.search(rf'\b{head}\b', comment['body'])
                or datetime.fromisoformat(comment['updated_at']) > datetime.fromisoformat(vote['at'])):
            return False
    return True


def main():
    repo, base = os.environ['GITHUB_REPOSITORY'], os.environ['GITHUB_SHA']
    if repo not in PROJECTS or os.environ['GITHUB_REF'] != 'refs/heads/main':
        raise SystemExit('Not a configured main branch')

    def api(path, *args):
        return json.loads(subprocess.check_output(['gh', 'api', f'repos/{repo}/{path}', *args], timeout=30))

    def content(path, ref):
        return api(f'contents/{path}?ref={ref}', '-H', 'Accept: application/vnd.github.raw+json')

    policy = content('.forgemesh/policy.json', base)
    revision = api('git/ref/heads/forgemesh-state')['object']['sha']
    state = content('state.json', revision)
    for tid, task in state['tasks'].items():
        if task['status'] != 'READY_TO_MERGE' or not re.fullmatch('[A-Z]+-[0-9]+', tid) or task['id'] != tid:
            continue
        sub = task['submission']
        number, head = sub['pr'], sub['head_sha']
        if type(number) is not int or number < 1 or not re.fullmatch('[0-9a-f]{40}', head):
            raise ValueError('Invalid submission')
        path = f'pulls/{number}'
        definition = content(f'.forgemesh/tasks/{tid}.json', base)
        comparison = api(f'compare/{base}...{head}?per_page=1')
        if comparison['status'] != 'ahead':
            continue
        files = comparison['files']
        checks = api(f'commits/{head}/check-runs?per_page=100')
        pr = api(path)
        if not eligible(repo=repo, base=base, now=datetime.now(timezone.utc), policy=policy, state=state,
                        task=task, definition=definition, pr=pr, files=files, checks=checks) or not verified_sources(
                            api, repo, task, pr, comparison, checks):
            print(f'{tid}: outside automatic integration policy')
            continue
        # A filename ending in .md can still be a symlink, executable or submodule.
        tree = api(f'git/trees/{head}?recursive=1')
        if tree['truncated'] or not any(e['path'] == files[0]['filename'] and e['mode'] == '100644'
                                        and e['sha'] == files[0]['sha'] for e in tree['tree']):
            continue
        if not protected_base(api, repo, base):
            raise SystemExit('Required branch protections are missing or invalid')
        if (api('git/ref/heads/main')['object']['sha'] != base
                or api('git/ref/heads/forgemesh-state')['object']['sha'] != revision):
            raise SystemExit('Base or coordinator changed; wait for reconciliation')
        # No standing merge request: a later pause or new commit must require a fresh decision.
        result = api(f'{path}/merge', '-X', 'PUT', '-f', f'sha={head}', '-f', 'merge_method=merge')
        if result['merged'] is not True:
            raise SystemExit('GitHub refused integration')
        print(f'{tid}: integrated #{number} at {head}')
        return
    print('No eligible submissions')


if __name__ == '__main__':
    main()
