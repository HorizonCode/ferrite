/*
 * Ferrite Bun HTTP port-sharing preload.
 *
 * Bun's cluster module shares `net` servers through the primary, but every
 * `node:http` server in a worker binds its own socket. When the OS does not
 * support SO_REUSEPORT (macOS, Windows), all requests then reach one worker.
 * This file routes plain `http` servers through a shared `net` server, so
 * Bun's cluster spreads connections across the workers on every platform.
 *
 * Ferrite passes it with `--preload` to Bun cluster workers only, and it stays
 * inert under Node and outside a cluster worker.
 *
 * It patches only the servers that `http.createServer()` and
 * `new http.Server()` return. The `http` prototype is never changed, because
 * Bun builds `https` servers from the same prototype: a prototype patch would
 * send TLS through the net shim, where the handshake fails. Bun's
 * `https.createServer()` and `https.Server` also use the http path, so the
 * shim is removed again on every server they return. `Bun.serve()` does not
 * use `node:http` at all.
 */
'use strict';

(() => {
  const isBun = typeof Bun !== 'undefined' && typeof Bun.spawn === 'function';
  if (!isBun) return;

  let cluster;
  try {
    cluster = require('cluster');
  } catch (_) {
    return;
  }
  if (!cluster || !cluster.isWorker) return;

  const http = require('http');
  const net = require('net');
  if (!http || !http.Server || http.__ferriteSharedHttp) return;

  const originalListen = http.Server.prototype.listen;

  function sharedListen(...rawArgs) {
    const server = this;
    const shared = net.createServer((socket) => server.emit('connection', socket));
    shared.on('listening', () => server.emit('listening'));
    shared.on('error', (err) => server.emit('error', err));
    shared.on('close', () => server.emit('close'));

    // Keep the usual http.Server surface working on the shim.
    Object.defineProperty(server, 'listening', {
      get: () => shared.listening,
      configurable: true,
    });
    server.address = () => shared.address();
    server.close = (callback) => shared.close(callback);
    server.__ferriteSharedNet = shared;

    // `this` in a listen callback is the http server, as in Node.
    const args = rawArgs.slice();
    const last = args[args.length - 1];
    if (typeof last === 'function') {
      args[args.length - 1] = function () {
        return last.call(server);
      };
    }
    shared.listen(...args);
    return server;
  }
  sharedListen.__ferriteSharedListen = true;

  // Give one plain http server its own listen; the shared prototype stays as is.
  function install(server) {
    if (!server || typeof server.listen !== 'function') return server;
    if (server.listen && server.listen.__ferriteSharedListen) return server;
    Object.defineProperty(server, 'listen', {
      value: sharedListen,
      configurable: true,
      writable: true,
    });
    return server;
  }

  // Drop the shim again, so a TLS server keeps the real listen().
  function uninstall(server) {
    if (server && Object.prototype.hasOwnProperty.call(server, 'listen')) {
      delete server.listen;
    }
    return server;
  }

  const originalCreateServer = http.createServer;
  http.createServer = function (...args) {
    return install(originalCreateServer.apply(this, args));
  };

  const RealServer = http.Server;
  http.Server = new Proxy(RealServer, {
    construct(target, args, newTarget) {
      return install(Reflect.construct(target, args, newTarget));
    },
    apply(target, thisArg, args) {
      return install(Reflect.apply(target, thisArg, args));
    },
  });

  // Bun's https servers are built through the http path, so undo the shim on
  // everything the https API returns. TLS keeps its own socket.
  let https = null;
  try {
    https = require('https');
  } catch (_) {
    https = null;
  }
  if (https && https.Server) {
    const originalHttpsCreateServer = https.createServer;
    https.createServer = function (...args) {
      return uninstall(originalHttpsCreateServer.apply(this, args));
    };
    https.Server = new Proxy(https.Server, {
      construct(target, args, newTarget) {
        return uninstall(Reflect.construct(target, args, newTarget));
      },
      apply(target, thisArg, args) {
        return uninstall(Reflect.apply(target, thisArg, args));
      },
    });
  }

  http.__ferriteSharedHttp = { originalListen, uninstall };
})();
