// Ferrite module entry point. Modules are ordinary Node processes managed by
// the daemon; they receive their configuration through the environment as
// FERRITE_MODULE_CONFIG (JSON).
'use strict';

const config = (() => {
  try {
    return JSON.parse(process.env.FERRITE_MODULE_CONFIG || '{}');
  } catch (_) {
    return {};
  }
})();

console.log('[ferrite-module] started', JSON.stringify(config));

setInterval(() => {
  // Modules stay alive and react to config changes delivered by the daemon.
}, 30_000).unref();
