import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  downloadUrl,
  installerFor,
  manifestFor,
  platformsFor,
  releaseVersion,
  updaterLabel,
  withDownloads,
} from './release-assets.mjs';

// The files on the v2.10.0 release, as tauri-action named them.
const V2_10_0 = [
  'latest.json',
  'Zephyr_2.10.0_aarch64.app.tar.gz',
  'Zephyr_2.10.0_aarch64.app.tar.gz.sig',
  'Zephyr_2.10.0_aarch64.dmg',
  'Zephyr_2.10.0_x64-setup.exe',
  'Zephyr_2.10.0_x64-setup.exe.sig',
];

/** A manifest for a release with these files, each .sig holding "sig of <its name>". */
function manifest(names, { required = [], tag = 'v2.10.0' } = {}) {
  const signatures = new Map(names.map((name) => [name, `  sig of ${name}\n`]));
  return manifestFor({
    release: { tag_name: tag, body: 'notes' },
    assets: names.map((name) => ({ name })),
    signatures,
    required,
    version: '2.10.0',
    repository: 'z3k-md/zephyr',
    pubDate: '2026-01-01T00:00:00.000Z',
  });
}

test('every platform the release requires has a signed bundle', () => {
  // REQUIRED_PLATFORMS in release.yml.
  const { platforms } = manifest(V2_10_0, { required: ['windows-x86_64', 'darwin-aarch64'] });
  assert.deepEqual(Object.keys(platforms).sort(), ['darwin-aarch64', 'windows-x86_64']);
});

test('manifestFor: a native Mac bundle overrides the universal one', () => {
  const { platforms } = manifest([
    'Zephyr_2.10.0_aarch64.app.tar.gz',
    'Zephyr_2.10.0_aarch64.app.tar.gz.sig',
    'Zephyr_2.10.0_universal.app.tar.gz',
    'Zephyr_2.10.0_universal.app.tar.gz.sig',
  ]);
  assert.equal(
    platforms['darwin-aarch64'].signature,
    'sig of Zephyr_2.10.0_aarch64.app.tar.gz.sig'
  );
  assert.equal(
    platforms['darwin-x86_64'].signature,
    'sig of Zephyr_2.10.0_universal.app.tar.gz.sig'
  );
});

test('manifestFor: a missing required platform throws, naming it', () => {
  assert.throws(
    () => manifest(V2_10_0, { required: ['windows-x86_64', 'windows-aarch64', ''] }),
    /release v2\.10\.0 has no signed bundle for windows-aarch64$/
  );
});

test('manifestFor: a bundle without its .sig is left out', () => {
  const { platforms } = manifest([
    'Zephyr_2.10.0_x64-setup.exe',
    'Zephyr_2.10.0_aarch64.app.tar.gz',
    'Zephyr_2.10.0_aarch64.app.tar.gz.sig',
  ]);
  assert.deepEqual(Object.keys(platforms), ['darwin-aarch64']);
});

test('manifestFor: bundles link to the tag, never a draft path', () => {
  const { platforms } = manifest(V2_10_0, { tag: 'nightly' });
  for (const { url } of Object.values(platforms)) {
    assert.match(url, /^https:\/\/github\.com\/z3k-md\/zephyr\/releases\/download\/nightly\//);
    assert.doesNotMatch(url, /untagged/);
  }
  assert.equal(
    downloadUrl('z3k-md/zephyr', 'v2.10.0', 'Zephyr 2.10.0.exe'),
    'https://github.com/z3k-md/zephyr/releases/download/v2.10.0/Zephyr%202.10.0.exe'
  );
});

test('releaseVersion: VERSION wins over the tag, which loses its v', () => {
  assert.equal(releaseVersion({ tag_name: 'v2.10.0' }), '2.10.0');
  assert.equal(releaseVersion({ tag_name: 'v2.10.0' }, ''), '2.10.0');
  assert.equal(releaseVersion({ tag_name: 'nightly' }, '2.11.0-nightly.3'), '2.11.0-nightly.3');
});

test('platformsFor', () => {
  assert.deepEqual(platformsFor('Zephyr_2.10.0_aarch64.app.tar.gz'), ['darwin-aarch64']);
  assert.deepEqual(platformsFor('Zephyr_2.10.0_universal.app.tar.gz'), [
    'darwin-aarch64',
    'darwin-x86_64',
  ]);
  assert.deepEqual(platformsFor('Zephyr_2.10.0_x64-setup.exe'), ['windows-x86_64']);
  assert.deepEqual(platformsFor('Zephyr_2.10.0_arm64-setup.exe'), ['windows-aarch64']);
  assert.deepEqual(platformsFor('Zephyr_2.10.0_aarch64.dmg'), []);
  assert.deepEqual(platformsFor('Zephyr_2.10.0_x64-setup.exe.sig'), []);
  assert.deepEqual(platformsFor('latest.json'), []);
});

test('every v2.10.0 file gets a label', () => {
  for (const name of V2_10_0) {
    const label = installerFor(name, '2.10.0')?.label ?? updaterLabel(name);
    assert.ok(label, `${name} has no label`);
  }
});

test('installerFor', () => {
  assert.deepEqual(installerFor('Zephyr_2.10.0_x64-setup.exe', '2.10.0'), {
    os: 'Windows',
    label: 'Zephyr 2.10.0 for Windows',
  });
  assert.deepEqual(installerFor('Zephyr_2.10.0_aarch64.dmg', '2.10.0'), {
    os: 'macOS',
    label: 'Zephyr 2.10.0 for Mac (Apple silicon)',
  });
  assert.deepEqual(installerFor('Zephyr_2.10.0_x64_en-US.msi', '2.10.0'), {
    os: 'Windows',
    label: 'Zephyr 2.10.0 for Windows (MSI)',
  });
  assert.equal(installerFor('Zephyr_2.10.0_aarch64.app.tar.gz', '2.10.0'), null);
  assert.equal(installerFor('Zephyr_2.10.0_x64-setup.exe.sig', '2.10.0'), null);
  assert.equal(installerFor('latest.json', '2.10.0'), null);
});

test('updaterLabel', () => {
  assert.match(updaterLabel('latest.json'), /manifest/);
  assert.match(updaterLabel('Zephyr_2.10.0_x64-setup.exe.sig'), /signature/);
  assert.match(updaterLabel('Zephyr_2.10.0_aarch64.app.tar.gz'), /Mac update/);
  assert.equal(updaterLabel('Zephyr_2.10.0_aarch64.dmg'), null);
});

test('withDownloads replaces its own section and keeps the notes', () => {
  const links = [{ label: 'Zephyr 2.10.0 for Windows', url: 'https://example.com/a.exe' }];
  const once = withDownloads('## Features\n\n* a thing\n', links);
  assert.match(once, /^<!-- downloads -->\n## Download\n/);
  assert.match(once, /- \*\*\[Zephyr 2\.10\.0 for Windows\]\(https:\/\/example\.com\/a\.exe\)\*\*/);
  assert.ok(once.endsWith('## Features\n\n* a thing\n'));
  assert.equal(withDownloads(once, links), once);
  assert.match(withDownloads(null, links), /<!-- \/downloads -->\n$/);
});
