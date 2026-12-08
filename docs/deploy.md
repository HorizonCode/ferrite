# Deployment

`fe deploy` implements PM2's SSH/git deployment workflow. It shells out to the
system `ssh` and `git`, so keys, agents and `~/.ssh/config` work as usual.

## Configuration

Add a `deploy` block to the ecosystem file:

```js
module.exports = {
  apps: [{ name: 'api', script: './server.js' }],
  deploy: {
    production: {
      user: 'deploy',
      host: ['1.2.3.4', '5.6.7.8'],
      ref: 'origin/main',
      repo: 'git@github.com:org/repo.git',
      path: '/var/www/app',
      key: '~/.ssh/deploy_key',
      ssh_options: 'StrictHostKeyChecking=no',
      fetch: 'git fetch --all',
      'pre-setup': 'apt-get install -y git',
      'post-setup': 'npm ci',
      'pre-deploy': 'npm ci',
      'post-deploy': 'npm run build && fe reload ecosystem.config.js --env production',
      'pre-deploy-local': 'echo "deploying $NODE_ENV"',
      env: { NODE_ENV: 'production' },
    },
  },
};
```

## Commands

```sh
fe deploy ecosystem.config.js production setup    # clone + first-time layout
fe deploy ecosystem.config.js production          # fetch, reset, pre/post deploy
fe deploy ecosystem.config.js production update   # same as above
fe deploy ecosystem.config.js production revert 2 # go back two commits
fe deploy ecosystem.config.js production curr     # show the current revision
fe deploy ecosystem.config.js production prev     # show the previous revision
fe deploy ecosystem.config.js production exec "npm run migrate"
fe deploy ecosystem.config.js production list     # list environments/targets
fe deploy ecosystem.config.js production --force  # re-clone in setup
```

## Remote layout

```
<path>/
  source/     git clone of the configured repo
  current -> source
  shared/     persistent files shared between releases
```

`setup` creates the layout and clones only when `source` is empty (or missing);
`--force` re-clones. `update` fetches, hard-resets to `ref`, runs `pre-deploy`,
re-points `current`, then runs `post-deploy` inside `current`. `revert N` checks
out `HEAD~N` and re-runs `post-deploy`.

## Behaviour notes

- Commands run through `bash -lc`, with the `env` map exported first.
- `pre-deploy-local` runs on the local machine before touching any host.
- Multiple hosts are processed in order; the first failure aborts the run.
- The ecosystem file is never uploaded — the `post-deploy` command is expected
  to be present on the host (normally as part of the repository).
- Ferrite does not implement zero-downtime deploy orchestration beyond the
  `reload` call in `post-deploy`.
