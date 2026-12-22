// What each file Tauri uploads to a release is, by its name, and the GitHub calls that read a
// release. updater-manifest.mjs and release-downloads.mjs go through these;
// release-assets.test.mjs pins them to real release file names, so a change in Tauri's naming
// fails Checks instead of a release.

const API = 'https://api.github.com';

/** A GitHub request that throws on a failed response. `path` is an API path or a full URL. */
export async function github(path, init = {}) {
  const { GITHUB_TOKEN } = process.env;
  const response = await fetch(path.startsWith('https://') ? path : `${API}${path}`, {
    ...init,
    headers: {
      Accept: 'application/vnd.github+json',
      'X-GitHub-Api-Version': '2022-11-28',
      ...(GITHUB_TOKEN ? { Authorization: `Bearer ${GITHUB_TOKEN}` } : {}),
      ...init.headers,
    },
  });
  if (!response.ok) {
    throw new Error(
      `${init.method ?? 'GET'} ${path} failed: ${response.status} ${await response.text()}`
    );
  }
  return response;
}

/** The version a release is for: VERSION when set (nightly tags aren't versions), else its tag. */
export function releaseVersion(release, override) {
  return override || release.tag_name.replace(/^v/, '');
}

/** A release and its files, by id. `repo` is the repository's API path. */
export async function releaseById(repo, id) {
  const release = await (await github(`${repo}/releases/${id}`)).json();
  const assets = await (await github(`${repo}/releases/${id}/assets?per_page=100`)).json();
  return { release, assets };
}

/**
 * The release RELEASE_ID names in GITHUB_REPOSITORY, its files, its version and the API path of
 * the repository.
 */
export async function loadRelease(env = process.env) {
  const { GITHUB_REPOSITORY, RELEASE_ID, VERSION } = env;
  for (const [name, value] of Object.entries({ GITHUB_REPOSITORY, RELEASE_ID })) {
    if (!value) throw new Error(`${name} is required`);
  }
  const repo = `/repos/${GITHUB_REPOSITORY}`;
  const { release, assets } = await releaseById(repo, RELEASE_ID);
  return { repo, release, assets, version: releaseVersion(release, VERSION) };
}

/**
 * Where a release file downloads from once the release is published. Built from the tag: a
 * draft's browser_download_url names an "untagged-…" path that 404s after publishing.
 */
export function downloadUrl(repository, tag, name) {
  return `https://github.com/${repository}/releases/download/${encodeURIComponent(
    tag
  )}/${encodeURIComponent(name)}`;
}

const MAC_ARCHES = { universal: ['aarch64', 'x86_64'], aarch64: ['aarch64'], x64: ['x86_64'] };
const WINDOWS_ARCHES = { x64: 'x86_64', arm64: 'aarch64', x86: 'i686' };

/** Maps an updater bundle file name to the platform keys the Tauri updater looks up. */
export function platformsFor(name) {
  const mac = name.match(/_(universal|aarch64|x64)\.app\.tar\.gz$/);
  if (mac) return MAC_ARCHES[mac[1]].map((arch) => `darwin-${arch}`);
  const windows = name.match(/_(x64|arm64|x86)-setup\.exe$/);
  if (windows) return [`windows-${WINDOWS_ARCHES[windows[1]]}`];
  return [];
}

/**
 * The updater bundles whose .sig is uploaded too, each with its signature file. Universal ones
 * come first so a native build for the same architecture overwrites them.
 */
export function signedBundles(assets) {
  const byName = new Map(assets.map((asset) => [asset.name, asset]));
  return assets
    .filter((asset) => asset.name.endsWith('.sig'))
    .sort((a, b) => Number(b.name.includes('_universal')) - Number(a.name.includes('_universal')))
    .map((sig) => ({ sig, bundle: byName.get(sig.name.slice(0, -'.sig'.length)) }))
    .filter(({ bundle }) => bundle && platformsFor(bundle.name).length > 0);
}

/**
 * The updater's manifest for a release. `signatures` maps each signature file's name to its
 * text; it throws when a platform in `required` has no signed bundle.
 */
export function manifestFor({
  release,
  assets,
  signatures,
  required,
  version,
  repository,
  pubDate = new Date().toISOString(),
}) {
  const platforms = {};
  for (const { sig, bundle } of signedBundles(assets)) {
    const url = downloadUrl(repository, release.tag_name, bundle.name);
    for (const key of platformsFor(bundle.name)) {
      platforms[key] = { signature: signatures.get(sig.name).trim(), url };
    }
  }
  const missing = required.filter((key) => key && !platforms[key]);
  if (missing.length > 0) {
    throw new Error(`release ${release.tag_name} has no signed bundle for ${missing.join(', ')}`);
  }
  return { version, notes: release.body ?? '', pub_date: pubDate, platforms };
}

const MAC_CHIPS = {
  universal: 'Apple silicon and Intel',
  aarch64: 'Apple silicon',
  x64: 'Intel',
};
const WINDOWS_CHIPS = { x64: '', arm64: ' (Arm)', x86: ' (32-bit)' };

/** What a person downloading the file is getting, or null for files nobody opens by hand. */
export function installerFor(name, version) {
  const windows = name.match(/_(x64|arm64|x86)-setup\.exe$/);
  if (windows)
    return { os: 'Windows', label: `Zephyr ${version} for Windows${WINDOWS_CHIPS[windows[1]]}` };
  const windowsMsi = name.match(/_(x64|arm64|x86)_[\w-]+\.msi$/);
  if (windowsMsi) {
    return {
      os: 'Windows',
      label: `Zephyr ${version} for Windows${WINDOWS_CHIPS[windowsMsi[1]]} (MSI)`,
    };
  }
  const mac = name.match(/_(universal|aarch64|x64)\.dmg$/);
  if (mac) return { os: 'macOS', label: `Zephyr ${version} for Mac (${MAC_CHIPS[mac[1]]})` };
  if (/\.AppImage$/.test(name))
    return { os: 'Linux', label: `Zephyr ${version} for Linux (AppImage)` };
  if (/\.deb$/.test(name)) return { os: 'Linux', label: `Zephyr ${version} for Linux (.deb)` };
  if (/\.rpm$/.test(name)) return { os: 'Linux', label: `Zephyr ${version} for Linux (.rpm)` };
  return null;
}

/** The label for a file only the updater reads. */
export function updaterLabel(name) {
  if (name === 'latest.json' || name === 'nightly.json')
    return 'Update manifest (used by Zephyr to update itself)';
  if (name.endsWith('.sig')) return 'Update signature (used by Zephyr to update itself)';
  if (name.endsWith('.app.tar.gz')) return 'Mac update package (used by Zephyr to update itself)';
  return null;
}

const START = '<!-- downloads -->';
const END = '<!-- /downloads -->';

/** The notes with a Downloads section on top, replacing one an earlier run added. */
export function withDownloads(body, links) {
  const rest = (body ?? '').replace(new RegExp(`${START}[\\s\\S]*?${END}\\n*`), '');
  const lines = links.map((link) => `- **[${link.label}](${link.url})**`);
  const section = [
    START,
    '## Download',
    '',
    ...lines,
    '',
    'Linux builds are coming later. Already installed? Zephyr updates itself.',
    END,
    '',
  ].join('\n');
  return `${section}\n${rest}`.trimEnd() + '\n';
}
