// Docker updater module for Ferrite.
//
// Checks Docker Compose stacks on a timer. When `compose pull` downloads a new
// image for a watched service, the stack is recreated: `fe restart <app>` for
// an app that Ferrite manages, or `compose up -d` for a stack outside Ferrite.
//
// Configuration: DOCKER_UPDATER_CONFIG, or `docker-updater.json` next to this
// file. One check, then exit: `node index.js --once`
'use strict';

const { exec } = require('node:child_process');
const fs = require('node:fs');
const path = require('node:path');
const { promisify } = require('node:util');

// `exec` runs the line through the platform shell, which is what the engine
// commands need: they quote paths and may name a `.cmd` file on Windows.
const runShell = promisify(exec);
const ONCE = process.argv.includes('--once');
const TAG = 'docker-updater';

function stamp() {
  return new Date().toISOString();
}

function log(message) {
  console.log(`[${TAG}] ${stamp()} ${message}`);
}

function fail(message) {
  console.error(`[${TAG}] ${stamp()} ${message}`);
}

/** Read the JSON configuration. A bad file stops the module, with a reason. */
function readConfig() {
  const file =
    process.env.DOCKER_UPDATER_CONFIG ||
    [path.join(__dirname, 'docker-updater.json'), path.join(process.cwd(), 'docker-updater.json')]
      .find((candidate) => fs.existsSync(candidate));

  if (!file) {
    throw new Error(
      'no configuration: set DOCKER_UPDATER_CONFIG or put docker-updater.json next to index.js',
    );
  }
  const config = JSON.parse(fs.readFileSync(file, 'utf8'));
  if (!Array.isArray(config.stacks) || config.stacks.length === 0) {
    throw new Error(`${file}: "stacks" must be a non-empty array`);
  }
  for (const stack of config.stacks) {
    if (!stack.dir) {
      throw new Error(`${file}: every stack needs a "dir" that holds the compose file`);
    }
  }
  return {
    interval: Number(config.interval) > 0 ? Number(config.interval) : 3600,
    engine: config.engine || 'docker',
    fe: config.fe || 'fe',
    stacks: config.stacks.map((stack) => ({
      dir: path.resolve(path.dirname(file), stack.dir),
      file: stack.file || '',
      project: stack.project || '',
      app: stack.app || '',
      services: Array.isArray(stack.services) ? stack.services : [],
      name: stack.name || stack.project || path.basename(stack.dir),
    })),
    file,
  };
}

/** Quote one argument for `sh -c` / `cmd /c`. */
function quote(value) {
  return `"${String(value).replace(/"/g, '')}"`;
}

/** Run one command line in `dir`, and return its output instead of throwing. */
async function run(line, dir, timeout) {
  try {
    const { stdout, stderr } = await runShell(line, {
      cwd: dir,
      timeout,
      maxBuffer: 32 * 1024 * 1024,
      windowsHide: true,
      env: { ...process.env, DOCKER_CLI_HINTS: 'false' },
    });
    return { ok: true, text: `${stdout}${stderr}` };
  } catch (error) {
    const text = `${error.stdout || ''}${error.stderr || ''}`.trim() || error.message;
    return { ok: false, text };
  }
}

function lastLine(text) {
  return (
    text
      .trim()
      .split(/\r?\n/)
      .filter(Boolean)
      .pop() || 'no output'
  );
}

/** The compose command of one stack, with the fixed options in front. */
function compose(stack, config, args) {
  const parts = [quote(config.engine), 'compose'];
  if (stack.file) parts.push('-f', quote(stack.file));
  if (stack.project) parts.push('--project-name', quote(stack.project));
  return [...parts, ...args].join(' ');
}

/** The image of every watched service, from the compose file itself. */
async function serviceImages(stack, config) {
  const result = await run(
    compose(stack, config, ['config', '--format', 'json']),
    stack.dir,
    120_000,
  );
  if (!result.ok) {
    throw new Error(`compose config failed: ${lastLine(result.text)}`);
  }
  const start = result.text.indexOf('{');
  const end = result.text.lastIndexOf('}');
  if (start < 0 || end < start) {
    throw new Error('compose config printed no JSON');
  }
  const document = JSON.parse(result.text.slice(start, end + 1));
  const images = [];
  for (const [service, entry] of Object.entries(document.services || {})) {
    if (stack.services.length && !stack.services.includes(service)) continue;
    if (!entry || !entry.image) continue;
    images.push({ service, image: entry.image });
  }
  return images;
}

/** The local ID of one image, or an empty string when it is not present. */
async function imageId(image, config, dir) {
  const result = await run(
    `${quote(config.engine)} image inspect --format "{{.Id}}" ${quote(image)}`,
    dir,
    120_000,
  );
  if (!result.ok) return '';
  const id = lastLine(result.text);
  return id.startsWith('sha256:') ? id : '';
}

/** `online`, `stopped`, or null when `fe` cannot tell. */
async function appStatus(name, config, dir) {
  const result = await run(`${quote(config.fe)} jlist`, dir, 120_000);
  if (!result.ok) return { status: null, reason: lastLine(result.text) };
  const start = result.text.indexOf('[');
  const end = result.text.lastIndexOf(']');
  if (start < 0 || end < start) {
    return { status: null, reason: 'fe jlist printed no JSON' };
  }
  let records;
  try {
    records = JSON.parse(result.text.slice(start, end + 1));
  } catch {
    return { status: null, reason: 'fe jlist printed broken JSON' };
  }
  const record = records.find((entry) => entry.name === name);
  return { status: record ? record.status : null, reason: '' };
}

/** Recreate the containers of one stack after a new image arrived. */
async function recreate(stack, config, services) {
  if (stack.app) {
    const state = await appStatus(stack.app, config, stack.dir);
    if (state.status !== 'online') {
      log(
        `${stack.name}: app \`${stack.app}\` is ${state.status || 'not found'}; ` +
          'the new image is used on the next start',
      );
      return;
    }
    const result = await run(`${quote(config.fe)} restart ${quote(stack.app)}`, stack.dir, 300_000);
    if (!result.ok) {
      fail(`${stack.name}: fe restart failed: ${lastLine(result.text)}`);
      return;
    }
    log(`${stack.name}: new image for ${services.join(', ')}; restarted app \`${stack.app}\``);
    return;
  }

  // No Ferrite app: only a running stack may be recreated, so a stack the user
  // stopped stays stopped.
  const running = await run(compose(stack, config, ['ps', '-q']), stack.dir, 120_000);
  if (!running.ok) {
    fail(`${stack.name}: compose ps failed: ${lastLine(running.text)}`);
    return;
  }
  if (!running.text.trim()) {
    log(`${stack.name}: new image ready; the stack is not running, nothing to recreate`);
    return;
  }
  const result = await run(
    compose(stack, config, ['up', '-d', '--remove-orphans']),
    stack.dir,
    900_000,
  );
  if (!result.ok) {
    fail(`${stack.name}: compose up failed: ${lastLine(result.text)}`);
    return;
  }
  log(`${stack.name}: new image for ${services.join(', ')}; containers recreated`);
}

/** Pull one stack, then recreate it when an image changed. */
async function check(stack, config) {
  const images = await serviceImages(stack, config);
  if (!images.length) {
    log(`${stack.name}: no watched service in ${stack.dir}; skipped`);
    return;
  }

  const before = new Map();
  for (const entry of images) {
    before.set(entry.service, await imageId(entry.image, config, stack.dir));
  }

  const pull = await run(
    compose(stack, config, ['pull', '--quiet', ...images.map((entry) => quote(entry.service))]),
    stack.dir,
    900_000,
  );
  if (!pull.ok) {
    fail(`${stack.name}: pull failed: ${lastLine(pull.text)}`);
    return;
  }

  const changed = [];
  for (const entry of images) {
    const after = await imageId(entry.image, config, stack.dir);
    const was = before.get(entry.service);
    // A missing image before the pull is a first run, not an update.
    if (was && after && was !== after) changed.push(entry.service);
  }

  if (!changed.length) {
    log(`${stack.name}: up to date`);
    return;
  }
  await recreate(stack, config, changed);
}

/** One pass over every configured stack. */
async function tick(config) {
  for (const stack of config.stacks) {
    try {
      await check(stack, config);
    } catch (error) {
      fail(`${stack.name}: ${error.message}`);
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

log(`watching ${config.stacks.length} stack(s) from ${config.file}`);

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
