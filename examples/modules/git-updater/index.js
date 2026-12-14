// Git updater module for Ferrite.
//
// Checks git checkouts on a timer. When the upstream branch has a new commit,
// the module pulls it, installs dependencies and runs a build when the change
// needs them, then restarts the app with `fe restart`.
//
// Configuration: GIT_UPDATER_CONFIG, or `git-updater.json` next to this file.
// One check, then exit: `node index.js --once`
'use strict';

const { execFile } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const { promisify } = require('node:util');

const run = promisify(execFile);
const ONCE = process.argv.includes('--once');

// Files that mean "install the dependencies again" when one of them changes.
const MANIFESTS = [
  'package.json',
  'package-lock.json',
  'npm-shrinkwrap.json',
  'bun.lock',
  'bun.lockb',
  'yarn.lock',
  'pnpm-lock.yaml',
  'requirements.txt',
  'pyproject.toml',
  'poetry.lock',
  'Pipfile',
  'Pipfile.lock',
  'go.mod',
  'go.sum',
  'Cargo.toml',
  'Cargo.lock',
];

function stamp() {
  return new Date().toISOString();
}

function log(message) {
  console.log(`[git-updater] ${stamp()} ${message}`);
}

function fail(message) {
  console.error(`[git-updater] ${stamp()} ${message}`);
}

/** Read the JSON configuration. A bad file stops the module, with a reason. */
function readConfig() {
  const file =
    process.env.GIT_UPDATER_CONFIG ||
    [path.join(__dirname, 'git-updater.json'), path.join(process.cwd(), 'git-updater.json')]
      .find((candidate) => fs.existsSync(candidate));

  if (!file) {
    throw new Error(
      'no configuration: set GIT_UPDATER_CONFIG or put git-updater.json next to index.js',
    );
  }
  const config = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (!Array.isArray(config.apps) || config.apps.length === 0) {
    throw new Error(`${file}: "apps" must be a non-empty array`);
  }
  return {
    interval: Number(config.interval) > 0 ? Number(config.interval) : 300,
    fe: config.fe || 'fe',
    apps: config.apps,
    file,
  };
}

/** Run git in one checkout, with no prompt for a password. */
async function git(dir, args) {
  const { stdout } = await run('git', ['-C', dir, ...args], {
    env: { ...process.env, GIT_TERMINAL_PROMPT: '0' },
    timeout: 120_000,
    maxBuffer: 8 * 1024 * 1024,
  });
  return stdout.trim();
}

/** Run a shell command line in the checkout, and return its output. */
async function sh(command, dir, timeout) {
  const shell = process.platform === 'win32' ? 'cmd' : 'sh';
  const flags = process.platform === 'win32' ? ['/d', '/s', '/c'] : ['-c'];
  const { stdout, stderr } = await run(shell, [...flags, command], {
    cwd: dir,
    timeout,
    maxBuffer: 16 * 1024 * 1024,
    env: { ...process.env, GIT_TERMINAL_PROMPT: '0' },
  });
  const text = `${stdout}${stderr}`.trim();
  return text.split('\n').slice(-3).join(' | ');
}

/** The package manager of a checkout, from the files it contains. */
function packageManager(dir) {
  const has = (name) => fs.existsSync(path.join(dir, name));
  if (has('bun.lock') || has('bun.lockb')) return 'bun';
  if (has('pnpm-lock.yaml')) return 'pnpm';
  if (has('yarn.lock')) return 'yarn';
  if (has('package-lock.json') || has('package.json')) return 'npm';
  return null;
}

/** The command that installs dependencies, or null when none is needed. */
function installCommand(app, dir, changed) {
  if (app.install === false || app.install === 'off') return null;
  // A manifest change is the only reason to install. The app entry can replace
  // the detected command, but it cannot ask for an install without a change.
  if (!changed.some((file) => MANIFESTS.includes(file))) return null;
  if (typeof app.install === 'string' && app.install.trim()) return app.install;
  const manager = packageManager(dir);
  if (!manager) return null;
  if (manager === 'npm' && fs.existsSync(path.join(dir, 'package-lock.json'))) {
    return 'npm ci';
  }
  return `${manager} install`;
}

/** The build command, or null when the app has no build step. */
function buildCommand(app, dir) {
  if (app.build === false || app.build === 'off') return null;
  if (typeof app.build === 'string' && app.build.trim()) return app.build;
  const manifest = path.join(dir, 'package.json');
  if (!fs.existsSync(manifest)) return null;
  try {
    const scripts = JSON.parse(fs.readFileSync(manifest, 'utf8')).scripts || {};
    if (!scripts.build) return null;
  } catch {
    return null;
  }
  return `${packageManager(dir) || 'npm'} run build`;
}

/** Check one checkout, and update it when the upstream branch is ahead. */
async function update(app, config) {
  const dir = app.path;
  if (!dir) throw new Error('every entry in "apps" needs a "path"');
  const name = app.app || path.basename(dir);

  await git(dir, ['fetch', '--quiet']);

  let remote;
  try {
    remote = await git(dir, ['rev-parse', '@{u}']);
  } catch {
    log(`${name}: ${dir} has no upstream branch; skipped`);
    return;
  }
  const local = await git(dir, ['rev-parse', 'HEAD']);
  if (local === remote) {
    log(`${name}: up to date`);
    return;
  }

  const dirty = await git(dir, ['status', '--porcelain', '--untracked-files=no']);
  if (dirty) {
    fail(`${name}: local changes in ${dir}; pull skipped`);
    return;
  }

  const branch = await git(dir, ['rev-parse', '--abbrev-ref', 'HEAD']);
  log(`${name}: ${branch} is behind ${remote.slice(0, 7)}; pulling`);
  await git(dir, ['pull', '--ff-only', '--quiet']);
  const head = await git(dir, ['rev-parse', 'HEAD']);
  if (head === local) {
    log(`${name}: nothing to pull`);
    return;
  }
  const changed = (await git(dir, ['diff', '--name-only', local, head]))
    .split('\n')
    .filter(Boolean);
  log(`${name}: now at ${head.slice(0, 7)} (${changed.length} file(s) changed)`);

  // A failed install or build keeps the app on its old process: the restart is
  // skipped, so a broken update does not stop the service.
  const install = installCommand(app, dir, changed);
  if (install) {
    log(`${name}: ${install}`);
    try {
      log(`${name}: ${await sh(install, dir, 600_000)}`);
    } catch (error) {
      fail(`${name}: install failed: ${error.message}; restart skipped`);
      return;
    }
  }

  const build = buildCommand(app, dir);
  if (build) {
    log(`${name}: ${build}`);
    try {
      log(`${name}: ${await sh(build, dir, 1_800_000)}`);
    } catch (error) {
      fail(`${name}: build failed: ${error.message}; restart skipped`);
      return;
    }
  }

  log(`${name}: ${config.fe} restart ${name}`);
  try {
    await sh(`${config.fe} restart ${name}`, dir, 120_000);
    log(`${name}: restarted`);
  } catch (error) {
    fail(`${name}: restart failed: ${error.message}`);
    fail(`${name}: the new code is in place; restart it by hand after a fix`);
  }
}

/** One pass over every configured checkout. */
async function tick(config) {
  for (const app of config.apps) {
    try {
      await update(app, config);
    } catch (error) {
      fail(`${app.app || app.path}: ${error.message}`);
    }
  }
}

let config;
try {
  config = readConfig();
} catch (error) {
  fail(error.message);
  process.exit(1);
}

log(`watching ${config.apps.length} app(s) from ${config.file}`);

if (ONCE) {
  tick(config).then(() => process.exit(0));
} else {
  let busy = false;
  const timer = setInterval(async () => {
    if (busy) {
      log('previous check still runs; this one is skipped');
      return;
    }
    busy = true;
    try {
      await tick(config);
    } finally {
      busy = false;
    }
  }, config.interval * 1000);
  tick(config);
  timer.unref();
  // Keep the process alive between checks.
  setInterval(() => {}, 60_000);
}
