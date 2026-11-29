#!/usr/bin/env python3
"""Single owner gate: verified artifacts -> GitHub prerelease -> crates.io."""
import importlib.util
import json
import os
from pathlib import Path
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
import release_policy as policy
import release_registry as registry

spec = importlib.util.spec_from_file_location('distribution_public', HERE / 'release-public.py')
pub = importlib.util.module_from_spec(spec)
spec.loader.exec_module(pub)
s = pub.s
REQUEST_FIELDS = {'publication_commit', 'verifier_commit', 'verifier_run', 'verifier_attempt',
    'artifact', 'artifact_sha256', 'verification_sha256', 'name', 'notes', 'notes_sha256', 'registry_plan_sha256'}
FIRST_NAME_INTERVAL_SECONDS = 660  # Reviewed fixed policy; request JSON cannot disable it.
CLI_CONTINUATION = {
    'run': '45086142841', 'attempt': '1', 'artifact': '14779392510',
    'sha256': '0004cd1c663bdb4256cc455072a45f6bf432b0d6f9ca87af8191e0ae7885dd85',
    'existing': [], 'remaining': ['yetlet-cli'],
}


def request():
    s.bind_record(s.records.environment())
    r = s.records.loads(os.environ['PUBLICATION_REQUEST'])
    s.require(type(r) is dict and set(r) in (REQUEST_FIELDS, REQUEST_FIELDS | {'continuation'}))
    for key in ('publication_commit', 'verifier_commit'):
        s.require(s.records.token(r[key], s.records.COMMIT))
    for key in ('verifier_run', 'verifier_attempt', 'artifact'):
        s.require(s.records.token(r[key], s.records.NUM))
    for key in ('artifact_sha256', 'verification_sha256', 'notes_sha256', 'registry_plan_sha256'):
        s.require(s.records.token(r[key], s.records.SHA))
    s.require(type(r['name']) is str and 0 < len(r['name']) <= 256)
    s.require(type(r['notes']) is str and 0 < len(r['notes'].encode()) <= 8192
              and s.sha(r['notes'].encode()) == r['notes_sha256'])
    if 'continuation' in r:
        s.require(s.RECORD['schema'] in (1, 3))
        c = r['continuation']
        s.require(type(c) is dict and set(c) == {'run', 'attempt', 'artifact', 'sha256', 'existing', 'remaining'})
        s.require(all(s.records.token(c[k], s.records.NUM) for k in ('run', 'attempt', 'artifact')))
        s.require(s.records.token(c['sha256'], s.records.SHA))
        if s.RECORD['schema'] == 3:
            s.require(c == CLI_CONTINUATION)
        else:
            s.require(c['existing'] == ['yetlet-actions'] and type(c['remaining']) is list
                      and len(c['remaining']) == 15 and all(type(n) is str for n in c['remaining'])
                      and set(c['remaining']) == s.PACKAGES - {'yetlet-actions'})
    return r


def gate(r, approved=False):
    s.require(policy.automatic())
    for key, expected in {'GITHUB_EVENT_NAME': 'workflow_dispatch', 'GITHUB_REPOSITORY': 'bohewu/yetlet',
        'GITHUB_REPOSITORY_ID': '1409587171', 'GITHUB_REPOSITORY_OWNER_ID': '35250002',
        'GITHUB_REF': 'refs/heads/master', 'GITHUB_SHA': r['publication_commit'],
        'PUBLICATION_WORKFLOW_SHA': r['publication_commit'],
        'PUBLICATION_WORKFLOW_REF': 'bohewu/yetlet/.github/workflows/release-publish.yml@refs/heads/master',
        'GITHUB_RUN_ATTEMPT': '1'}.items():
        s.require(os.environ.get(key) == expected)
    s.require(subprocess.check_output(['git', 'rev-parse', 'HEAD'], text=True).strip() == r['publication_commit'])
    s.require('ACTIONS_ID_TOKEN_REQUEST_URL' not in os.environ)
    branch = pub.api('/branches/master')
    s.require(branch['protected'] is True and branch['commit']['sha'] == r['publication_commit'])
    policy.ci(r['publication_commit'], pub.api)
    environment = pub.api('/environments/release-publish')
    policies = pub.api('/environments/release-publish/deployment-branch-policies?per_page=100')
    s.environment_gate(environment, policies, 'release-publish')
    s.run_gate(pub.api('/actions/runs/' + r['verifier_run'] + '/attempts/' + r['verifier_attempt']),
        r['verifier_run'], r['verifier_commit'], 'master', '.github/workflows/release-result-verify.yml',
        r['verifier_attempt'])
    s.artifact_gate(pub.api('/actions/artifacts/' + r['artifact']), r['verifier_run'], r['verifier_commit'],
        r['artifact'], r['artifact_sha256'], 'verified-publication-' + r['verifier_run'] + '-' + r['verifier_attempt'])
    if approved:
        if 'continuation' in r:
            s.require(os.environ.get('GITHUB_JOB') == 'registry-continuation')
        approvals = pub.api('/actions/runs/' + os.environ['GITHUB_RUN_ID'] + '/approvals')
        s.require(any(a['state'] == 'approved' and a['user']['id'] == 35250002 and
            any(e['id'] == environment['id'] for e in a['environments']) for a in approvals))


def distribution(r, work):
    """Re-derive both frozen plans and their joined approval before any mutation."""
    original = work / 'verified'
    names = pub.names() - {'SIGNING-APPROVAL.json'} | {'RESULT-VERIFICATION.json'}
    raw = s.download('/actions/artifacts/' + r['artifact'] + '/zip')
    s.unpack_zip(raw, r['artifact_sha256'], original, {n: s.checksums.MAX_FILE_BYTES for n in names})
    verification = s.read(original / 'RESULT-VERIFICATION.json')
    s.require(s.sha(verification) == r['verification_sha256'])
    proof = s.load(verification)
    s.require(proof['verifier_commit'] == r['verifier_commit'] and
        proof['verifier_run'] == r['verifier_run'] and proof['verifier_attempt'] == r['verifier_attempt'])
    subjects = {v['name']: v['digest']['sha256'] for v in s.load(
        s.read(original / 'PROVENANCE-UNSIGNED.json'))['subject']}
    reg, bodies = registry.prepare(s.RECORD, original, subjects)
    s.require(s.records.digest(reg) == r['registry_plan_sha256'])
    if pub.stable_sdk():
        s.require([row['name'] for row in reg['packages']] == ['yetlet', 'yetlet-browser'])
    approval = {'schema': 2, 'record_sha256': s.records.digest(s.RECORD), 'source': s.C,
        'signer_commit': s.RECORD['signer_commit'], 'verification_sha256': r['verification_sha256'],
        'manifest_sha256': proof['manifest_sha256'], 'provenance_bundle_sha256': proof['provenance_bundle_sha256'],
        'accepted': True, **pub.combined_destination(), 'registry_upload': True,
        'registry_plan_sha256': r['registry_plan_sha256'], 'publication_request_sha256': s.records.digest(r)}
    # This is a private preflight calculation. Only the approved job may publish it.
    directory = work / 'public'
    directory.mkdir(mode=0o700)
    for name in pub.names() - {'SIGNING-APPROVAL.json'}:
        s.write(directory / name, s.read(original / name))
    s.json_write(directory / 'SIGNING-APPROVAL.json', approval)
    plan = {'schema': 2, 'record_sha256': s.records.digest(s.RECORD), 'release_id': str(s.RELEASE_ID),
        'name': r['name'], 'notes_sha256': r['notes_sha256'], 'verification_sha256': r['verification_sha256'],
        'approval_sha256': s.sha(s.read(directory / 'SIGNING-APPROVAL.json')),
        'registry_plan_sha256': r['registry_plan_sha256'], 'publication_request_sha256': s.records.digest(r),
        'assets': [{'name': n, 'size': len(s.read(directory / n)), 'sha256': s.sha(s.read(directory / n))}
                   for n in sorted(pub.names())]}
    pub.plan(plan)
    blobs = pub.public_inputs(plan, directory, r['notes'].encode(), verification)
    # A contents:read token cannot read a Draft. Only public tag reads occur here.
    # The approved stage checks Draft metadata/assets before its first mutation.
    pub.tag()
    return plan, blobs, reg, bodies


def original_publication(r, work, names):
    """Recover the exact plans from an owner-approved failed run."""
    c = r['continuation']
    run = pub.api('/actions/runs/' + c['run'] + '/attempts/' + c['attempt'])
    s.require(run['id'] == int(c['run']) and run['run_attempt'] == int(c['attempt'])
        and run['event'] == 'workflow_dispatch' and run['head_branch'] == 'master'
        and run['path'] == '.github/workflows/release-publish.yml'
        and run['status'] == 'completed' and run['conclusion'] == 'failure'
        and run['repository']['id'] == 1409587171 and run['head_repository']['id'] == 1409587171
        and s.records.token(run['head_sha'], s.records.COMMIT)
        and c['run'] != os.environ.get('GITHUB_RUN_ID'))
    a = pub.api('/actions/artifacts/' + c['artifact'])
    s.artifact_gate(a, c['run'], run['head_sha'], c['artifact'], c['sha256'],
                   'publication-result-' + c['run'] + '-' + c['attempt'])
    env = pub.api('/environments/release-publish')
    approvals = pub.api('/actions/runs/' + c['run'] + '/approvals')
    s.require(any(v['state'] == 'approved' and v['user']['id'] == 35250002
        and any(e['id'] == env['id'] for e in v['environments']) for v in approvals))
    prior = work / 'prior'
    s.unpack_zip(s.download('/actions/artifacts/' + c['artifact'] + '/zip'), c['sha256'], prior,
                 {name: 65536 for name in names})
    original = {k: r[k] for k in REQUEST_FIELDS}
    original['publication_commit'] = run['head_sha']
    frozen = work / 'frozen'
    frozen.mkdir()
    p, blobs, reg, bodies = distribution(original, frozen)
    s.require(s.load(s.read(prior / 'PUBLICATION-PLAN.json')) == p
              and s.load(s.read(prior / 'REGISTRY-PLAN.json')) == reg)
    return p, blobs, reg, bodies, prior, original


def continuation_distribution(r, work):
    names = {'PUBLICATION-PLAN.json', 'REGISTRY-PLAN.json', 'PUBLICATION-RESULT.json',
             'GITHUB-PUBLICATION.json', 'REGISTRY-RESULT.json'}
    p, blobs, reg, bodies, prior, original = original_publication(r, work, names)
    c = r['continuation']
    result = s.load(s.read(prior / 'PUBLICATION-RESULT.json'))
    s.require(result['schema'] == 1 and result['status'] == 'incomplete'
        and result['github'] == 'published_and_verified' and result['registry'] == 'attempted'
        and result['automatic_retry'] is False and result['record_sha256'] == s.records.digest(s.RECORD)
        and result['publication_request_sha256'] == s.records.digest(original)
        and result['failure'] == {'phase': 'registry-publish', 'operation': 'validation',
                                  'class': 'validation', 'http_status': None})
    first, _ = registry.continuation_rows(reg, {k: c[k] for k in ('existing', 'remaining')})
    previous_registry = s.load(s.read(prior / 'REGISTRY-RESULT.json'))
    s.require(previous_registry == {'schema': 1, 'plan_sha256': s.records.digest(reg), 'status': 'incomplete',
        'packages': [{'name': first['name'], 'status': 'attempted', 'sha256': first['sha256']}],
        'consumer': 'not_attempted', 'error': {'class': 'validation', 'http_status': None}})
    github = s.load(s.read(prior / 'GITHUB-PUBLICATION.json'))
    s.require(github['schema'] == 1 and github['action'] == 'publish'
        and github['record_sha256'] == p['record_sha256'] and github['plan_sha256'] == s.records.digest(p)
        and github['release_id'] == p['release_id'] and github['source'] == s.C
        and github['tag'] == s.TAG and github['notes_sha256'] == p['notes_sha256']
        and github['automatic_retry'] is False and github['registry_upload'] is False)
    return p, blobs, reg, bodies, github


def cli_continuation_distribution(r, work):
    names = {'PUBLICATION-PLAN.json', 'REGISTRY-PLAN.json', 'PUBLICATION-RESULT.json'}
    p, blobs, reg, bodies, prior, original = original_publication(r, work, names)
    result = s.load(s.read(prior / 'PUBLICATION-RESULT.json'))
    s.require(result == {'schema': 1, 'status': 'incomplete', 'automatic_retry': False,
        'github': 'publish_attempted', 'registry': 'not_attempted',
        'record_sha256': s.records.digest(s.RECORD), 'publication_request_sha256': s.records.digest(original),
        'failure': {'phase': 'github-publish', 'operation': 'api-read', 'class': 'http', 'http_status': 403}})
    return p, blobs, reg, bodies


def public_cli_release(p):
    assets = pub.published_assets(p)
    return {'schema': 1, 'action': 'preserved_existing_release', 'release_id': p['release_id'],
            'original_plan_sha256': s.records.digest(p), 'github_mutations': False,
            'assets': [{'id': a['id'], 'name': a['name'], 'size': a['size'], 'sha256': a['digest'][7:]}
                       for a in assets]}


def published_release(p, previous):
    """Read-only preservation check against the original exact-byte readback."""
    release = pub.release(p, False)
    expected = {a['name']: a for a in p['assets']}
    original = {a['name']: a for a in previous['assets']}
    s.require(len(original) == len(previous['assets']) == 20 and set(original) == set(expected))
    actual = release['assets']
    s.require(len(actual) == 20 and {a['name'] for a in actual} == set(expected))
    for a in actual:
        old, wanted = original[a['name']], expected[a['name']]
        s.require(a['state'] == 'uploaded' and type(a['id']) is int and a['id'] == old['id']
            and a['size'] == old['size'] == wanted['size']
            and a['digest'] == 'sha256:' + old['sha256'] == 'sha256:' + wanted['sha256'])
    return {'schema': 1, 'action': 'preserved_existing_release', 'release_id': p['release_id'],
            'original_plan_sha256': s.records.digest(p), 'assets': previous['assets'], 'github_mutations': False}


LEGACY_CLI_BINDINGS = s.records.LEGACY_CLI_VERSIONS


def resolved_cli_project(project, cli_version, explicit_sdk, policy_bytes, *, context='archive'):
    """New-CLI explicit consumer proof; never reinterpret a legacy default pin."""
    import tomllib
    receipt = s.records.loads((project / '.yetlet/sdk-resolution.json').read_bytes())
    lock = (project / 'Cargo.lock').read_bytes()
    sdk = receipt['sdk']
    policy = s.records.sdk_policy(policy_bytes, cli_version, context=context)
    s.require(type(receipt['schema']) is int and receipt['schema'] == 1 and receipt['cli_version'] == cli_version
              and sdk['policy'] == policy['revision'] and sdk['policy_sha256'] == s.sha(policy_bytes)
              and receipt['cargo_lock_sha256'] == s.sha(lock)
              and sdk['requested'] == sdk['version'] == explicit_sdk
              and sdk['source'] == 'registry-refresh' and sdk['registry'] == 'https://index.crates.io/'
              and sdk['template'] == 'native' and len(sdk['packages']) == 1)
    package = sdk['packages'][0]
    s.require(package['name'] == 'yetlet' and s.records.token(package['checksum'], s.records.SHA)
              and s.records.token(package['metadata_sha256'], s.records.SHA)
              and type(package['validated_at']) is int and package['validated_at'] > 0)
    entries = [p for p in tomllib.loads(lock.decode())['package'] if p['name'] == 'yetlet']
    s.require(len(entries) == 1 and entries[0]['version'] == explicit_sdk
              and entries[0].get('source') == 'registry+https://github.com/rust-lang/crates.io-index'
              and entries[0].get('checksum') == package['checksum'])
    import release_cli_consumer
    release_cli_consumer.check_startup(project, receipt, policy, 'native')
    return receipt, lock


def cli_consumer(version, output):
    """Install the exact published executable anonymously; do not compile it as an SDK."""
    sdk_version = s.records.cli_sdk_version(version)
    modern = version not in LEGACY_CLI_BINDINGS
    # /tmp and group-writable Rustup ancestors fail the installed CLI's probes.
    # Only owned temporary copies change mode; shared tools/Runner policy stay fixed.
    with tempfile.TemporaryDirectory(prefix='yetlet-cli-consumer-',
                                     dir=Path.home() if modern else None) as temporary:
        root = Path(temporary)
        env = {k: os.environ[k] for k in ('PATH', 'HOME', 'RUSTUP_HOME', 'SSL_CERT_FILE', 'SSL_CERT_DIR',
               'HTTPS_PROXY', 'HTTP_PROXY', 'NO_PROXY') if k in os.environ}
        env.update(CARGO_HOME=str(root / 'cargo-home'), RUSTUP_TOOLCHAIN='1.99.0',
                   CARGO_BUILD_JOBS='2', CARGO_TERM_COLOR='never')
        cargo = ['cargo', '+1.99.0']
        if modern:
            import release_cli_consumer
            env = release_cli_consumer.protected_rust_env(root, env)
            (root / 'target').mkdir(mode=0o700)
            env['CARGO_TARGET_DIR'] = str(root / 'target')
            cargo = [str(root / 'rust/bin/cargo')]
        args = [*cargo, 'install', 'yetlet-cli', '--version', version,
                '--locked', '--root', str(root / 'install'), '--bin', 'yetlet']
        result = subprocess.run(args, cwd=root, env=env, capture_output=True, timeout=600)
        (output / 'consumer-install.stdout').write_bytes(result.stdout)
        (output / 'consumer-install.stderr').write_bytes(result.stderr)
        s.require(result.returncode == 0)
        executable = root / 'install/bin/yetlet'
        if version not in LEGACY_CLI_BINDINGS:
            import release_cli_consumer
            installed = list((root / 'cargo-home/registry/src').glob('*/yetlet-cli-' + version))
            s.require(len(installed) == 1)
            package = installed[0]
            lock = (package / 'Cargo.lock').read_bytes()
            (output / 'REGISTRY-CONSUMER.lock').write_bytes(lock)
            # Its own package lock/build identity remains separate from every app.
            result = release_cli_consumer.qualify(executable, version, sdk_version, root, output, env,
                (package / 'resources/sdk-compatibility.json').read_bytes(), 'crates.io')
            result.update(lock_sha256=s.sha(lock), sdk_version=sdk_version, source_install=True)
            return result
        new_args = ['new', 'consumerapp', '--parent', str(root)]
        if version not in LEGACY_CLI_BINDINGS:
            # This is a fixed explicit consumer case, not an assertion that a
            # dynamic default must always equal the CLI's build dependency.
            new_args += ['--sdk-version', sdk_version]
        for label, argv in [('version', ['--version']), ('help', ['--help']),
                            ('new', new_args)]:
            result = subprocess.run([str(executable), *argv], cwd=root, env=env,
                                    capture_output=True, timeout=30 if version in LEGACY_CLI_BINDINGS else 180)
            (output / ('consumer-' + label + '.stdout')).write_bytes(result.stdout)
            (output / ('consumer-' + label + '.stderr')).write_bytes(result.stderr)
            s.require(result.returncode == 0)
            if label == 'version': s.require(result.stdout.strip() == ('yetlet ' + version).encode())
        import tomllib
        manifest = tomllib.loads((root / 'consumerapp/Cargo.toml').read_text())
        sdk = manifest['dependencies']['yetlet']
        s.require(sdk['version'] == '=' + sdk_version and 'path' not in sdk
                  and not {'patch', 'replace'} & set(manifest))
        installed = list((root / 'cargo-home/registry/src').glob('*/yetlet-cli-' + version + '/Cargo.lock'))
        s.require(len(installed) == 1)
        lock = installed[0].read_bytes()
        (output / 'REGISTRY-CONSUMER.lock').write_bytes(lock)
        result = {'status': 'PASS', 'lock_sha256': s.sha(lock), 'cli_exact_version': version,
                'sdk_version': sdk_version, 'source_install': True,
                'path_patches': False, 'credentials_forwarded': False}
        if version not in LEGACY_CLI_BINDINGS:
            receipt, app_lock = resolved_cli_project(root / 'consumerapp', version, sdk_version,
                (installed[0].parent / 'resources/sdk-compatibility.json').read_bytes())
            (output / 'REGISTRY-CONSUMER-APP.lock').write_bytes(app_lock)
            result.update(app_sdk_version=receipt['sdk']['version'], app_lock_sha256=s.sha(app_lock),
                          resolution_source=receipt['sdk']['source'], explicit_sdk_selection=True)
        return result


def consumer(version, output):
    """Fresh registry-only consumer; no publish token, path patch or source replacement."""
    if s.RECORD['schema'] == 3:
        return cli_consumer(version, output)
    with tempfile.TemporaryDirectory(prefix='yetlet-registry-consumer-') as temporary:
        root = Path(temporary)
        (root / 'src').mkdir()
        dependencies = '\n'.join(n + ' = "=' + version + '"' for n in sorted(s.PACKAGES))
        (root / 'Cargo.toml').write_text('[workspace]\n[package]\nname="yetlet-registry-consumer"\n'
            'version="0.0.0"\nedition="2024"\npublish=false\n[dependencies]\n' + dependencies + '\n')
        view = 'yetlet_core' if s.RECORD['schema'] == 1 else 'yetlet'
        (root / 'src/main.rs').write_text('fn main() { let _ = ' + view + '::View::text("registry consumer"); }\n')
        env = {k: os.environ[k] for k in ('PATH', 'HOME', 'RUSTUP_HOME', 'SSL_CERT_FILE', 'SSL_CERT_DIR',
               'HTTPS_PROXY', 'HTTP_PROXY', 'NO_PROXY') if k in os.environ}
        env.update({'CARGO_HOME': str(root / 'cargo-home'), 'RUSTUP_TOOLCHAIN': '1.99.0',
                    'CARGO_BUILD_JOBS': '2', 'CARGO_TERM_COLOR': 'never'})
        for label, args in [('resolve', ['generate-lockfile']), ('check', ['check', '--locked'])]:
            result = subprocess.run(['cargo', '+1.99.0', *args], cwd=root, env=env,
                                    capture_output=True, timeout=600)
            (output / ('consumer-' + label + '.stdout')).write_bytes(result.stdout)
            (output / ('consumer-' + label + '.stderr')).write_bytes(result.stderr)
            s.require(result.returncode == 0)
        lock = (root / 'Cargo.lock').read_bytes()
        (output / 'REGISTRY-CONSUMER.lock').write_bytes(lock)
        return {'status': 'PASS', 'lock_sha256': s.sha(lock), ('sixteen_exact_versions' if s.RECORD['schema'] == 1 else 'consolidated_exact_versions'): version,
                'path_patches': False, 'credentials_forwarded': False}


def verify_stable_consumer(reg, result, output):
    """Join both registry readbacks and the fresh locked consumer to the frozen archive pair."""
    s.require(result['plan_sha256'] == s.records.digest(reg) and result['consumer']['status'] == 'PASS')
    lock = s.read(output / 'REGISTRY-CONSUMER.lock')
    s.require(s.sha(lock) == result['consumer']['lock_sha256'])
    packages = [p for p in tomllib.loads(lock.decode())['package'] if p['name'] in s.PACKAGES]
    s.require(len(packages) == len(result['packages']) == len(reg['packages']) == 2)
    for row, confirmed in zip(reg['packages'], result['packages']):
        s.require(confirmed['name'] == row['name'] and confirmed['status'] == 'verified'
                  and confirmed['sha256'] == confirmed['index_sha256'] == confirmed['download_sha256'] == row['sha256'])
        s.require(any(p['name'] == row['name'] and p['version'] == reg['version']
                      and p['source'] == 'registry+https://github.com/rust-lang/crates.io-index'
                      and p['checksum'] == row['sha256'] for p in packages))


def main():
    s.require(sys.argv[1:] in (['preflight'], ['publish']))
    r = request()
    approved = sys.argv[1] == 'publish'
    output = s.outside(os.environ['PUBLICATION_OUTPUT'])
    output.mkdir(mode=0o700)
    receipt = {'schema': 1, 'record_sha256': s.records.digest(s.RECORD),
        'publication_request_sha256': s.records.digest(r), 'status': 'not_attempted',
        'github': 'not_attempted', 'registry': 'not_attempted', 'automatic_retry': False}
    stable = pub.stable_sdk()
    if stable:
        receipt['latest'] = 'not_attempted'
    phase = 'gate'
    cli_continuation = 'continuation' in r and s.RECORD['schema'] == 3
    try:
        gate(r, approved)
        with tempfile.TemporaryDirectory(prefix='yetlet-publication-') as temporary:
            phase = 'distribution'
            selection = None
            if cli_continuation:
                p, blobs, reg, bodies = cli_continuation_distribution(r, Path(temporary))
                phase = 'continuation-state'
                public_cli_release(p)
                s.json_write(output / 'CONTINUATION-PLAN.json', {'schema': 1,
                    'record_sha256': s.records.digest(s.RECORD), 'publication_request_sha256': s.records.digest(r),
                    'prior': r['continuation'], 'original_public_plan_sha256': s.records.digest(p),
                    'registry_plan_sha256': s.records.digest(reg), 'existing': [], 'remaining': ['yetlet-cli'],
                    'github_mutations': False, 'automatic_retry': False})
            elif 'continuation' in r:
                p, blobs, reg, bodies, previous_github = continuation_distribution(r, Path(temporary))
                phase = 'continuation-state'
                published_release(p, previous_github)
                selection = {k: r['continuation'][k] for k in ('existing', 'remaining')}
                existing = registry.reconcile(reg, selection)
                s.json_write(output / 'CONTINUATION-PLAN.json', {'schema': 1,
                    'record_sha256': s.records.digest(s.RECORD), 'publication_request_sha256': s.records.digest(r),
                    'prior': r['continuation'], 'original_public_plan_sha256': s.records.digest(p),
                    'registry_plan_sha256': s.records.digest(reg), 'existing': [existing],
                    'remaining': selection['remaining'], 'github_mutations': False, 'automatic_retry': False,
                    'wait_before_every_put_seconds': FIRST_NAME_INTERVAL_SECONDS,
                    'scheduled_wait_seconds': FIRST_NAME_INTERVAL_SECONDS * len(selection['remaining']),
                    'job_timeout_minutes': 210})
            else:
                p, blobs, reg, bodies = distribution(r, Path(temporary))
            if s.RECORD['schema'] == 3:
                s.require(len(reg['packages']) == 1 and reg['packages'][0]['name'] == 'yetlet-cli')
                registry.require_absent(reg['packages'][0], s.RECORD['version'])
            s.json_write(output / 'PUBLICATION-PLAN.json', p)
            s.json_write(output / 'REGISTRY-PLAN.json', reg)
            if not approved:
                if cli_continuation:
                    destination = 'Registry-only: preserve the existing GitHub release and publish the exact CLI package.\n'
                elif selection is not None:
                    destination = ('Registry-only: preserve existing GitHub release and yetlet-actions; '
                        'publish only the selected fifteen packages. '
                        'Wait 11 minutes before every unique PUT (165 minutes total); job bound 210 minutes. '
                        'Recheck source/owner approval/release after each wait; stop on any error including429.\n')
                elif stable:
                    destination = ('Destinations: GitHub pre-release without Latest, then crates.io (2 packages). '
                        'Promote this release to stable Latest only after both archive readbacks and the locked consumer pass.\n')
                else:
                    destination = 'Destinations: GitHub pre-release, then crates.io (' + str(len(s.PACKAGES)) + ' packages).\n'
                with open(os.environ['GITHUB_STEP_SUMMARY'], 'a') as summary:
                    summary.write('Publication preflight PASS\n\nSource: `' + s.C + '`\n\nVersion: `' +
                        s.RECORD['version'] + '`\n\nRequest SHA256: `' + s.records.digest(r) +
                        '`\n\nGitHub plan SHA256: `' + s.records.digest(p) + '`\n\nRegistry plan SHA256: `' +
                        s.records.digest(reg) + '`\n\n' + destination)
                receipt['status'] = 'preflight_pass'
                return
            phase = 'publication-recheck'
            gate(r, True)  # Recheck approval, source/CI and original artifact immediately before writes.
            if s.RECORD['schema'] == 3:
                registry.require_absent(reg['packages'][0], s.RECORD['version'])
            receipt['status'] = 'attempted'
            if 'continuation' in r:
                phase = 'published-release-recheck'
                preserved = public_cli_release(p) if cli_continuation else published_release(p, previous_github)
                s.json_write(output / 'GITHUB-PRESERVED.json', preserved)
                receipt['github'] = 'existing_public_release_verified'
                receipt['continuation'] = r['continuation']
            else:
                receipt['github'] = 'stage_attempted'
                registry.save(output / 'PUBLICATION-RESULT.json', receipt)
                phase = 'github-stage'
                pub.operate('stage', p, blobs, r['notes'].encode())
                receipt['github'] = 'publish_attempted'
                registry.save(output / 'PUBLICATION-RESULT.json', receipt)
                phase = 'github-publish'
                gh = pub.operate('publish', p, blobs, r['notes'].encode(), 'publish-exact-approved-plan')
                s.json_write(output / 'GITHUB-PUBLICATION.json', gh)
                receipt['github'] = 'published_and_verified'
            receipt['registry'] = 'attempted'
            registry.save(output / 'PUBLICATION-RESULT.json', receipt)
            phase = 'registry-publish'
            if selection is None:
                reg_result = registry.publish(reg, bodies, output / 'REGISTRY-RESULT.json')
            else:
                def before_put(row):
                    nonlocal phase
                    phase = 'continuation-wait'
                    print('registry continuation waiting before ' + row['name'] + ': ' +
                          str(FIRST_NAME_INTERVAL_SECONDS) + ' seconds', flush=True)
                    time.sleep(FIRST_NAME_INTERVAL_SECONDS)
                    phase = 'continuation-recheck'
                    gate(r, True)
                    published_release(p, previous_github)
                    phase = 'registry-publish'
                reg_result = registry.publish(reg, bodies, output / 'REGISTRY-RESULT.json',
                                              selection=selection, before_put=before_put)
            receipt['registry'] = 'published_and_verified'
            registry.save(output / 'PUBLICATION-RESULT.json', receipt)
            phase = 'registry-consumer'
            if stable:
                reg_result.update(status='consumer_in_progress', consumer='attempted')
                registry.save(output / 'REGISTRY-RESULT.json', reg_result)
            reg_result['consumer'] = consumer(s.RECORD['version'], output)
            if stable:
                verify_stable_consumer(reg, reg_result, output)
            reg_result['status'] = 'complete'
            registry.save(output / 'REGISTRY-RESULT.json', reg_result)
            if stable:
                phase = 'latest-recheck'
                gate(r, True)
                current = pub.published_assets(p)
                s.require({a['name']: a['id'] for a in current} == {a['name']: a['id'] for a in gh['assets']})
                # Bind the reason for moving Latest to the completed readbacks and consumer lock.
                receipt['registry_result_sha256'] = s.records.digest(reg_result)
                receipt['latest'] = 'attempted'
                registry.save(output / 'PUBLICATION-RESULT.json', receipt)
                phase = 'latest-publish'
                pub.http(pub.API + '/releases/' + str(s.RELEASE_ID), 'PATCH',
                         s.records.canonical({'prerelease': False, 'make_latest': 'true'}))
                phase = 'latest-readback'
                pub.release(p, False, prerelease=False)
                latest = pub.api('/releases/latest', False)
                s.require(latest is not None and latest['id'] == s.RELEASE_ID and latest['tag_name'] == s.TAG
                          and latest['target_commitish'] == s.C and latest['prerelease'] is False and latest['draft'] is False)
                receipt['latest'] = 'verified'
            receipt['status'] = 'complete'
    except Exception as error:
        receipt['status'] = 'incomplete'
        if stable and phase == 'registry-consumer':
            reg_result.update(status='incomplete', consumer='failed')
            registry.save(output / 'REGISTRY-RESULT.json', reg_result)
        detail = pub.failure_details(error)
        if isinstance(error, registry.RegistryError):
            detail = {'operation': 'registry',
                'class': error.kind if error.kind in {'http', 'transport', 'not_indexed', 'version_exists'} else 'internal',
                'http_status': error.status if type(error.status) is int and 400 <= error.status <= 599 else None}
        receipt['failure'] = dict(detail, phase=phase)
        print('publication failure: ' + json.dumps(receipt['failure'], sort_keys=True), file=sys.stderr)
        raise
    finally:
        registry.save(output / 'PUBLICATION-RESULT.json', receipt)


if __name__ == '__main__':
    try:
        main()
    except Exception:
        print('publication stopped; retained partial receipts, no automatic retry', file=sys.stderr)
        sys.exit(1)
