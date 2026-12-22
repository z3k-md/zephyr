import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { test } from 'node:test';

// updater-manifest.mjs and release-downloads.mjs run end to end in DRY_RUN against a fake
// GitHub: what they print and which requests they make.
const API = 'https://api.github.com/repos/z3k-md/zephyr';
const release = { tag_name: 'v2.10.0', body: '## Features\n\n* a thing\n' };
const assets = [
  'latest.json',
  'Zephyr_2.10.0_universal.app.tar.gz',
  'Zephyr_2.10.0_universal.app.tar.gz.sig',
  'Zephyr_2.10.0_aarch64.app.tar.gz',
  'Zephyr_2.10.0_aarch64.app.tar.gz.sig',
  'Zephyr_2.10.0_aarch64.dmg',
  'Zephyr_2.10.0_x64-setup.exe',
  'Zephyr_2.10.0_x64-setup.exe.sig',
  'Zephyr_2.10.0_x64_en-US.msi',
  'orphan.sig',
].map((name, id) => ({ id, name, label: '', url: `${API}/releases/assets/${id}` }));

const routes = {
  [`${API}/releases/7`]: JSON.stringify(release),
  [`${API}/releases/7/assets?per_page=100`]: JSON.stringify(assets),
  ...Object.fromEntries(
    assets
      .filter((asset) => asset.name.endsWith('.sig'))
      .map((asset) => [asset.url, `  signature of ${asset.name}\n`])
  ),
};

const fakeFetch = `
  const routes = JSON.parse(process.env.FAKE_ROUTES);
  globalThis.fetch = async (url, init = {}) => {
    console.error('FETCH ' + (init.method ?? 'GET') + ' ' + url + ' ' + init.headers.Accept);
    const body = routes[url];
    return new Response(body ?? 'not found', { status: body === undefined ? 404 : 200 });
  };
`;

function run(script, env = {}) {
  const result = spawnSync(
    process.execPath,
    ['--import', `data:text/javascript,${encodeURIComponent(fakeFetch)}`, script],
    {
      encoding: 'utf8',
      env: {
        ...process.env,
        FAKE_ROUTES: JSON.stringify(routes),
        GITHUB_REPOSITORY: 'z3k-md/zephyr',
        RELEASE_ID: '7',
        DRY_RUN: '1',
        GITHUB_TOKEN: '',
        VERSION: '',
        ...env,
      },
    }
  );
  const requests = result.stderr.split('\n').filter((line) => line.startsWith('FETCH '));
  return { ...result, requests };
}

const download = (name) => `https://github.com/z3k-md/zephyr/releases/download/v2.10.0/${name}`;

test('updater-manifest prints the manifest from the signed bundles', () => {
  const { status, stdout, requests } = run('scripts/updater-manifest.mjs', {
    REQUIRED_PLATFORMS: 'windows-x86_64, darwin-aarch64',
  });
  assert.equal(status, 0);
  const pubDate = stdout.match(/"pub_date": "([^"]+)"/)[1];
  assert.ok(!Number.isNaN(Date.parse(pubDate)));
  const manifest = {
    version: '2.10.0',
    notes: release.body,
    pub_date: pubDate,
    platforms: {
      'darwin-aarch64': {
        signature: 'signature of Zephyr_2.10.0_aarch64.app.tar.gz.sig',
        url: download('Zephyr_2.10.0_aarch64.app.tar.gz'),
      },
      'darwin-x86_64': {
        signature: 'signature of Zephyr_2.10.0_universal.app.tar.gz.sig',
        url: download('Zephyr_2.10.0_universal.app.tar.gz'),
      },
      'windows-x86_64': {
        signature: 'signature of Zephyr_2.10.0_x64-setup.exe.sig',
        url: download('Zephyr_2.10.0_x64-setup.exe'),
      },
    },
  };
  assert.equal(stdout, `${JSON.stringify(manifest, null, 2)}\n\n`);
  assert.deepEqual(requests, [
    `FETCH GET ${API}/releases/7 application/vnd.github+json`,
    `FETCH GET ${API}/releases/7/assets?per_page=100 application/vnd.github+json`,
    `FETCH GET ${API}/releases/assets/2 application/octet-stream`,
    `FETCH GET ${API}/releases/assets/4 application/octet-stream`,
    `FETCH GET ${API}/releases/assets/7 application/octet-stream`,
  ]);
});

test('a nightly manifest replaces the one on its own fixed release', () => {
  const uploads = 'https://uploads.github.com/repos/z3k-md/zephyr/releases/9/assets';
  const { status, stdout, requests } = run('scripts/updater-manifest.mjs', {
    DRY_RUN: '',
    MANIFEST_NAME: 'nightly.json',
    MANIFEST_RELEASE_ID: '9',
    FAKE_ROUTES: JSON.stringify({
      ...routes,
      [`${API}/releases/9`]: JSON.stringify({
        tag_name: 'nightly',
        upload_url: `${uploads}{?name,label}`,
      }),
      [`${API}/releases/9/assets?per_page=100`]: JSON.stringify([{ id: 50, name: 'nightly.json' }]),
      [`${API}/releases/assets/50`]: '',
      [`${uploads}?name=nightly.json`]: '{}',
    }),
  });
  assert.equal(status, 0);
  assert.match(stdout, /uploaded nightly\.json to nightly\n$/);
  assert.deepEqual(requests.slice(5), [
    `FETCH GET ${API}/releases/9 application/vnd.github+json`,
    `FETCH GET ${API}/releases/9/assets?per_page=100 application/vnd.github+json`,
    `FETCH DELETE ${API}/releases/assets/50 application/vnd.github+json`,
    `FETCH POST ${uploads}?name=nightly.json application/vnd.github+json`,
  ]);
});

test('a release manifest replaces latest.json on the release itself, read once', () => {
  const uploads = 'https://uploads.github.com/repos/z3k-md/zephyr/releases/7/assets';
  const { status, requests } = run('scripts/updater-manifest.mjs', {
    DRY_RUN: '',
    FAKE_ROUTES: JSON.stringify({
      ...routes,
      [`${API}/releases/7`]: JSON.stringify({ ...release, upload_url: `${uploads}{?name,label}` }),
      [`${API}/releases/assets/0`]: '',
      [`${uploads}?name=latest.json`]: '{}',
    }),
  });
  assert.equal(status, 0);
  assert.deepEqual(requests.slice(5), [
    `FETCH DELETE ${API}/releases/assets/0 application/vnd.github+json`,
    `FETCH POST ${uploads}?name=latest.json application/vnd.github+json`,
  ]);
});

test('updater-manifest takes VERSION over the tag', () => {
  const { status, stdout } = run('scripts/updater-manifest.mjs', { VERSION: '2.11.0-nightly.3' });
  assert.equal(status, 0);
  assert.match(stdout, /^\{\n {2}"version": "2\.11\.0-nightly\.3",/);
});

test('updater-manifest fails on a missing required platform', () => {
  const { status, stderr } = run('scripts/updater-manifest.mjs', {
    REQUIRED_PLATFORMS: 'windows-x86_64,linux-x86_64,windows-aarch64',
  });
  assert.notEqual(status, 0);
  assert.match(stderr, /release v2\.10\.0 has no signed bundle for linux-x86_64, windows-aarch64/);
});

test('both scripts require the repository and the release', () => {
  for (const script of ['scripts/updater-manifest.mjs', 'scripts/release-downloads.mjs']) {
    assert.match(run(script, { GITHUB_REPOSITORY: '' }).stderr, /GITHUB_REPOSITORY is required/);
    assert.match(run(script, { RELEASE_ID: '' }).stderr, /RELEASE_ID is required/);
  }
});

test('release-downloads prints the labels and the notes with downloads', () => {
  const { status, stdout, requests } = run('scripts/release-downloads.mjs');
  assert.equal(status, 0);
  assert.equal(
    stdout,
    [
      'latest.json -> Update manifest (used by Zephyr to update itself)',
      'Zephyr_2.10.0_universal.app.tar.gz -> Mac update package (used by Zephyr to update itself)',
      'Zephyr_2.10.0_universal.app.tar.gz.sig -> Update signature (used by Zephyr to update itself)',
      'Zephyr_2.10.0_aarch64.app.tar.gz -> Mac update package (used by Zephyr to update itself)',
      'Zephyr_2.10.0_aarch64.app.tar.gz.sig -> Update signature (used by Zephyr to update itself)',
      'Zephyr_2.10.0_aarch64.dmg -> Zephyr 2.10.0 for Mac (Apple silicon)',
      'Zephyr_2.10.0_x64-setup.exe -> Zephyr 2.10.0 for Windows',
      'Zephyr_2.10.0_x64-setup.exe.sig -> Update signature (used by Zephyr to update itself)',
      'Zephyr_2.10.0_x64_en-US.msi -> Zephyr 2.10.0 for Windows (MSI)',
      'orphan.sig -> Update signature (used by Zephyr to update itself)',
      '<!-- downloads -->',
      '## Download',
      '',
      `- **[Zephyr 2.10.0 for Windows](${download('Zephyr_2.10.0_x64-setup.exe')})**`,
      `- **[Zephyr 2.10.0 for Windows (MSI)](${download('Zephyr_2.10.0_x64_en-US.msi')})**`,
      `- **[Zephyr 2.10.0 for Mac (Apple silicon)](${download('Zephyr_2.10.0_aarch64.dmg')})**`,
      '',
      'Linux builds are coming later. Already installed? Zephyr updates itself.',
      '<!-- /downloads -->',
      '',
      '## Features',
      '',
      '* a thing',
      '',
      '',
    ].join('\n')
  );
  assert.deepEqual(requests, [
    `FETCH GET ${API}/releases/7 application/vnd.github+json`,
    `FETCH GET ${API}/releases/7/assets?per_page=100 application/vnd.github+json`,
  ]);
});

test('release-downloads takes VERSION over the tag', () => {
  const { stdout } = run('scripts/release-downloads.mjs', { VERSION: '2.11.0-nightly.3' });
  assert.match(stdout, /Zephyr_2\.10\.0_aarch64\.dmg -> Zephyr 2\.11\.0-nightly\.3 for Mac/);
});
