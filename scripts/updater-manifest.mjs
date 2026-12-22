// Builds the updater's latest.json from the signed bundles on a GitHub release and uploads it.
//
// The platform builds run in parallel, so letting each one merge its entry into latest.json
// can drop a platform when two jobs finish together. This runs once, after every build.
//
// Env: GITHUB_TOKEN, GITHUB_REPOSITORY, RELEASE_ID, REQUIRED_PLATFORMS (comma separated),
// DRY_RUN=1 to print the manifest without uploading. Nightlies also set VERSION (their tags
// aren't versions), MANIFEST_NAME (nightly.json) and MANIFEST_RELEASE_ID, the fixed release
// the manifest goes on.
import { github, loadRelease, manifestFor, signedBundles } from './release-assets.mjs';

const {
  GITHUB_REPOSITORY,
  RELEASE_ID,
  REQUIRED_PLATFORMS = '',
  MANIFEST_NAME = 'latest.json',
  MANIFEST_RELEASE_ID = RELEASE_ID,
  DRY_RUN,
} = process.env;

const { repo, release, assets, version } = await loadRelease();

const signatures = new Map();
for (const { sig } of signedBundles(assets)) {
  const response = await github(sig.url, { headers: { Accept: 'application/octet-stream' } });
  signatures.set(sig.name, await response.text());
}

const manifest = manifestFor({
  release,
  assets,
  signatures,
  required: REQUIRED_PLATFORMS.split(',').map((key) => key.trim()),
  version,
  repository: GITHUB_REPOSITORY,
});
const body = `${JSON.stringify(manifest, null, 2)}\n`;
console.log(body);

if (DRY_RUN) process.exit(0);

const target =
  MANIFEST_RELEASE_ID === RELEASE_ID
    ? release
    : await (await github(`${repo}/releases/${MANIFEST_RELEASE_ID}`)).json();
const targetAssets =
  target === release
    ? assets
    : await (await github(`${repo}/releases/${MANIFEST_RELEASE_ID}/assets?per_page=100`)).json();
const existing = targetAssets.find((asset) => asset.name === MANIFEST_NAME);
if (existing) {
  await github(`${repo}/releases/assets/${existing.id}`, { method: 'DELETE' });
}
const uploadUrl = target.upload_url.replace(/\{.*\}$/, '');
await github(`${uploadUrl}?name=${encodeURIComponent(MANIFEST_NAME)}`, {
  method: 'POST',
  headers: { 'Content-Type': 'application/json' },
  body,
});
console.log(`uploaded ${MANIFEST_NAME} to ${target.tag_name}`);
