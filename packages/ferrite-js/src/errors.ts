/** Base error: the daemon rejected a request, or the client could not talk to it. */
export class FerriteError extends Error {
  readonly warnings: string[];

  constructor(message: string, warnings: string[] = []) {
    super(message);
    this.name = "FerriteError";
    this.warnings = warnings;
  }
}

/** The daemon socket is unreachable or closed mid-request. */
export class FerriteConnectionError extends FerriteError {
  constructor(message: string) {
    super(message);
    this.name = "FerriteConnectionError";
  }
}

/** `fe-daemon` could not be found or started. */
export class FerriteDaemonError extends FerriteError {
  constructor(message: string) {
    super(message);
    this.name = "FerriteDaemonError";
  }
}

/** The home directory or socket path cannot be used. */
export class FerritePathError extends FerriteError {
  constructor(message: string) {
    super(message);
    this.name = "FerritePathError";
  }
}

/** A malformed frame arrived on the wire. */
export class FerriteProtocolError extends FerriteError {
  constructor(message: string) {
    super(message);
    this.name = "FerriteProtocolError";
  }
}
