import { EventEmitter } from "node:events";
import { createConnection, type Socket } from "node:net";
import { createInterface, type Interface } from "node:readline";
import { clearTimeout, setTimeout } from "node:timers";

import { FerriteError } from "./errors.js";
import { encodeFrame } from "./protocol.js";
import type { Event, SubscriptionOptions } from "./types.js";

type Waiter = {
  resolve: (result: IteratorResult<Event>) => void;
  reject: (error: Error) => void;
};

/**
 * Live daemon events from `pub.sock`.
 *
 * Events are delivered three ways: `for await (const event of stream)`, the
 * generic `"event"` listener, and one emitter event per channel
 * (`"process"`, `"log_out"`, `"log_err"`, `"msg"`, `"daemon"`), plus `"log"`
 * for the two log channels.
 */
export class EventStream extends EventEmitter implements AsyncIterable<Event> {
  private readonly queue: Event[] = [];
  private readonly waiters: Waiter[] = [];
  private finished = false;
  private readonly socket: Socket;
  private readonly reader: Interface;

  private constructor(socket: Socket) {
    super();
    this.socket = socket;
    this.reader = createInterface({ input: socket, crlfDelay: Infinity });
    this.reader.on("line", (line: string) => this.onLine(line));
    socket.on("error", (error: Error) => this.finish(error));
    socket.on("close", () => this.finish());
  }

  static open(
    socketPath: string,
    options: SubscriptionOptions = {},
  ): Promise<EventStream> {
    const subscription = {
      ids: options.ids ?? [],
      names: options.names ?? [],
      process: options.process ?? true,
      out: options.out ?? true,
      err: options.err ?? true,
      msg: options.msg ?? true,
    };
    return new Promise((resolve, reject) => {
      const socket = createConnection(socketPath);
      const timer = setTimeout(() => {
        socket.destroy();
        reject(new FerriteError(`cannot connect to ${socketPath}: timed out`));
      }, 5000);
      const onError = (error: Error) => {
        clearTimeout(timer);
        reject(new FerriteError(`cannot connect to ${socketPath}: ${error.message}`));
      };
      socket.once("error", onError);
      socket.once("connect", () => {
        clearTimeout(timer);
        socket.removeListener("error", onError);
        try {
          socket.write(encodeFrame(subscription));
        } catch (error) {
          socket.destroy();
          reject(
            error instanceof Error ? error : new FerriteError(String(error)),
          );
          return;
        }
        resolve(new EventStream(socket));
      });
    });
  }

  get closed(): boolean {
    return this.finished;
  }

  close(): void {
    if (this.finished) return;
    this.socket.destroy();
    this.finish();
  }

  [Symbol.asyncIterator](): AsyncIterator<Event> {
    return {
      next: () => this.nextEvent(),
      return: async () => {
        this.close();
        return { value: undefined, done: true };
      },
    };
  }

  private nextEvent(): Promise<IteratorResult<Event>> {
    const queued = this.queue.shift();
    if (queued) return Promise.resolve({ value: queued, done: false });
    if (this.finished) return Promise.resolve({ value: undefined, done: true });
    return new Promise((resolve, reject) => {
      this.waiters.push({ resolve, reject });
    });
  }

  private onLine(line: string): void {
    const trimmed = line.trim();
    if (!trimmed) return;
    let event: Event;
    try {
      event = JSON.parse(trimmed) as Event;
    } catch {
      return;
    }
    if (!event || typeof event.channel !== "string") return;
    this.push(event);
  }

  private push(event: Event): void {
    this.emit("event", event);
    this.emit(event.channel, event);
    if (event.channel === "log_out" || event.channel === "log_err") {
      this.emit("log", event);
    }
    const waiter = this.waiters.shift();
    if (waiter) {
      waiter.resolve({ value: event, done: false });
    } else {
      this.queue.push(event);
    }
  }

  private finish(error?: Error): void {
    if (this.finished) return;
    this.finished = true;
    this.reader.close();
    for (const waiter of this.waiters.splice(0)) {
      waiter.resolve({ value: undefined, done: true });
    }
    if (error && this.listenerCount("error") > 0) this.emit("error", error);
    this.emit("close");
  }
}
