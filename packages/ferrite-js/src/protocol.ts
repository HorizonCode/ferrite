import { Buffer } from "node:buffer";
import { createConnection, type Socket } from "node:net";
import { clearTimeout, setTimeout } from "node:timers";

import { FerriteError, FerriteProtocolError } from "./errors.js";
import type { Reply } from "./types.js";

export const MAX_FRAME = 64 * 1024 * 1024;

export function encodeFrame(value: unknown): Buffer {
  const body = Buffer.from(JSON.stringify(value), "utf8");
  if (body.length > MAX_FRAME) {
    throw new FerriteProtocolError("frame exceeds the 64 MiB limit");
  }
  const header = Buffer.allocUnsafe(4);
  header.writeUInt32BE(body.length, 0);
  return Buffer.concat([header, body]);
}

interface WireResponse {
  id: number;
  ok: boolean;
  reply?: Reply;
  error?: string;
  warnings?: string[];
}

interface Pending {
  resolve: (value: { reply: unknown; warnings: string[] }) => void;
  reject: (error: Error) => void;
  timer: ReturnType<typeof setTimeout>;
}

/**
 * One daemon connection. Requests are serialized by the daemon, so responses
 * arrive in order; they are matched to pending callers in FIFO order.
 */
export class Connection {
  private buffer: Buffer = Buffer.alloc(0);
  private pending: Pending[] = [];
  private closed = false;

  private constructor(
    private readonly socket: Socket,
    private readonly timeoutMs: number,
  ) {
    socket.on("data", (chunk: Buffer) => this.onData(chunk));
    socket.on("error", (error: Error) => this.fail(error));
    socket.on("close", () =>
      this.fail(new FerriteProtocolError("the ferrite daemon closed the connection")),
    );
  }

  static connect(socketPath: string, timeoutMs: number): Promise<Connection> {
    return new Promise((resolve, reject) => {
      const socket = createConnection(socketPath);
      const timer = setTimeout(() => {
        socket.destroy();
        reject(
          new FerriteProtocolError(`cannot connect to ${socketPath}: timed out`),
        );
      }, timeoutMs);
      const onError = (error: Error) => {
        clearTimeout(timer);
        reject(
          new FerriteProtocolError(
            `cannot connect to ${socketPath}: ${error.message}`,
          ),
        );
      };
      socket.once("error", onError);
      socket.once("connect", () => {
        clearTimeout(timer);
        socket.removeListener("error", onError);
        resolve(new Connection(socket, timeoutMs));
      });
    });
  }

  get isClosed(): boolean {
    return this.closed;
  }

  request<T = Reply>(
    id: number,
    command: unknown,
  ): Promise<{ reply: T; warnings: string[] }> {
    if (this.closed) {
      return Promise.reject(
        new FerriteProtocolError("the connection to the ferrite daemon is closed"),
      );
    }
    return new Promise((resolve, reject) => {
      const timer = setTimeout(() => {
        this.fail(
          new FerriteProtocolError(`request timed out after ${this.timeoutMs} ms`),
        );
      }, this.timeoutMs);
      this.pending.push({
        resolve: resolve as Pending["resolve"],
        reject,
        timer,
      });
      try {
        this.socket.write(encodeFrame({ id, cmd: command }));
      } catch (error) {
        this.fail(error instanceof Error ? error : new Error(String(error)));
      }
    });
  }

  close(): void {
    if (this.closed) return;
    this.closed = true;
    for (const entry of this.pending.splice(0)) {
      clearTimeout(entry.timer);
      entry.reject(
        new FerriteProtocolError("the connection to the ferrite daemon is closed"),
      );
    }
    this.socket.end();
    this.socket.destroy();
  }

  private fail(error: Error): void {
    if (this.closed) return;
    this.closed = true;
    this.socket.destroy();
    const pending = this.pending.splice(0);
    for (const entry of pending) {
      clearTimeout(entry.timer);
      entry.reject(
        error instanceof FerriteError
          ? error
          : new FerriteError(`ferrite daemon connection lost: ${error.message}`),
      );
    }
  }

  private onData(chunk: Buffer): void {
    this.buffer =
      this.buffer.length === 0 ? chunk : Buffer.concat([this.buffer, chunk]);
    while (this.buffer.length >= 4) {
      const length = this.buffer.readUInt32BE(0);
      if (length > MAX_FRAME) {
        this.fail(new FerriteProtocolError("daemon frame exceeds the 64 MiB limit"));
        return;
      }
      if (this.buffer.length < 4 + length) return;
      const body = this.buffer.subarray(4, 4 + length);
      this.buffer = this.buffer.subarray(4 + length);

      let response: WireResponse;
      try {
        response = JSON.parse(body.toString("utf8")) as WireResponse;
      } catch {
        this.fail(new FerriteProtocolError("the daemon sent invalid JSON"));
        return;
      }

      const entry = this.pending.shift();
      if (!entry) continue;
      clearTimeout(entry.timer);
      if (!response.ok) {
        entry.reject(
          new FerriteError(
            response.error ?? "the ferrite daemon reported an error",
            response.warnings ?? [],
          ),
        );
        continue;
      }
      entry.resolve({
        reply: response.reply ?? { type: "ok" },
        warnings: response.warnings ?? [],
      });
    }
  }
}
