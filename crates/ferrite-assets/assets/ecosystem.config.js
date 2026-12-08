// Ferrite sample ecosystem file — PM2 compatible.
module.exports = {
  apps: [
    {
      name: 'api',
      script: './server.js',
      instances: 'max',
      exec_mode: 'cluster',
      max_memory_restart: '300M',
      watch: false,
      env: {
        NODE_ENV: 'development',
        PORT: 3000,
      },
      env_production: {
        NODE_ENV: 'production',
        PORT: 8080,
      },
    },
    {
      name: 'worker',
      script: './worker.js',
      instances: 1,
      exec_mode: 'fork',
      autorestart: true,
      max_restarts: 16,
      min_uptime: '2s',
      restart_delay: 1000,
    },
  ],

  deploy: {
    production: {
      user: 'deploy',
      host: ['1.2.3.4'],
      ref: 'origin/main',
      repo: 'git@github.com:org/repo.git',
      path: '/var/www/app',
      'pre-deploy-local': '',
      'post-deploy': 'npm install && fe reload ecosystem.config.js --env production',
      'pre-setup': '',
    },
  },
};
