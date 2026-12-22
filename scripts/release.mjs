// Runs semantic-release's core with the plugins .releaserc.json names and hands the result to
// later workflow jobs, which build the installers and publish the GitHub release.
import { appendFileSync, writeFileSync } from 'node:fs';
import semanticRelease, { getLogger, resolveConfig, resolveEnvCi } from '@semantic-release/core';

const cwd = process.cwd();
const env = process.env;
const context = {
  cwd,
  env,
  envCi: resolveEnvCi({ env, cwd }),
  stdout: process.stdout,
  stderr: process.stderr,
};
context.logger = getLogger(context);
const { options, plugins } = await resolveConfig(context, {}, { buildPlugins: true });

// The CI policy the semantic-release CLI adds on top of core: a local run only reports what it
// would release. (Its pull-request rule has nothing to do here: release.yml never runs on one.)
if (!context.envCi.isCi && !options.dryRun && !options.noCi) {
  context.logger.warn(
    'This run was not triggered in a known CI environment, running in dry-run mode.'
  );
  options.dryRun = true;
}
const result = await semanticRelease({ context: { ...context, options }, plugins });
const next = result ? result.nextRelease : undefined;

const outputs = { published: next ? 'true' : 'false' };
if (next) {
  outputs.version = next.version;
  outputs.tag = next.gitTag;
  if (process.env.RELEASE_NOTES_FILE) {
    writeFileSync(process.env.RELEASE_NOTES_FILE, next.notes ?? '');
  }
}

if (process.env.GITHUB_OUTPUT) {
  const lines = Object.entries(outputs).map(([key, value]) => `${key}=${value}`);
  appendFileSync(process.env.GITHUB_OUTPUT, `${lines.join('\n')}\n`);
}
console.log(outputs);
