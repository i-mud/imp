import { describe, expect, it, vi } from 'vitest';

import { RelayStateSource, type WebSocketLike } from '../src/lib/source/relay.ts';
import type { SourceEvent } from '../src/lib/source/types.ts';

class FakeWebSocket implements WebSocketLike {
  private readonly listeners = new Map<string, Array<(event: Event) => void>>();
  readonly url: string;
  readonly sent: string[] = [];
  closed = false;

  constructor(url: string) {
    this.url = url;
  }

  addEventListener(type: string, listener: (event: Event) => void): void {
    const listeners = this.listeners.get(type) ?? [];
    listeners.push(listener);
    this.listeners.set(type, listeners);
  }

  close(): void {
    this.closed = true;
  }

  send(data: string): void {
    this.sent.push(data);
  }

  emit(type: string, event: Event): void {
    for (const listener of this.listeners.get(type) ?? []) listener(event);
  }
}

function createSource(sockets: FakeWebSocket[]): RelayStateSource {
  return new RelayStateSource({
    url: 'ws://127.0.0.1:8787/state',
    reconnect: { initialDelayMs: 100, maxDelayMs: 1_000, factor: 2 },
    webSocketFactory: (url) => {
      const socket = new FakeWebSocket(url);
      sockets.push(socket);
      return socket;
    },
  });
}

const textFrame = JSON.stringify({
  type: 'text',
  protocol: 2,
  context: { session: 'session1', foreground: 1, connection: 1 },
  at: 150,
  text: 'The ancient troll snarls.',
});

const snapshotFrame = JSON.stringify({
  type: 'snapshot',
  protocol: 2,
  seq: 1,
  at: 100,
  context: { session: 'session1', foreground: 1, connection: 1 },
  state: {
    character: { name: 'Aria', hp: { current: 90, max: 100 }, mana: null, moves: null },
    target: null,
  },
});

describe('RelayStateSource', () => {
  it('sends authentication as the first frame when configured', () => {
    const sockets: FakeWebSocket[] = [];
    const events: SourceEvent[] = [];
    const source = new RelayStateSource({
      url: 'wss://example.test/state',
      authenticationToken: 'pairing-token',
      reconnect: { initialDelayMs: 100, maxDelayMs: 1_000, factor: 2 },
      webSocketFactory: (url) => {
        const socket = new FakeWebSocket(url);
        sockets.push(socket);
        return socket;
      },
    });

    source.start((event) => events.push(event));
    const socket = sockets[0];
    if (socket === undefined) throw new Error('expected relay socket');

    expect(socket.sent).toEqual([]);

    socket.emit('open', new Event('open'));

    expect(socket.sent.map((frame) => JSON.parse(frame))).toEqual([
      {
        type: 'auth',
        token: 'pairing-token',
      },
    ]);
    expect(events).not.toContainEqual({
      kind: 'connection',
      phase: 'connected',
      detail: null,
    });

    socket.emit(
      'message',
      new MessageEvent('message', {
        data: JSON.stringify({
          type: 'hello',
          protocol: 2,
          at: 100,
          relay: { name: 'imp-relay', version: '0.1.0' },
        }),
      }),
    );

    expect(events).toContainEqual({
      kind: 'connection',
      phase: 'connected',
      detail: null,
    });

    source.stop();
  });

  it('turns valid relay frames into source events', () => {
    const sockets: FakeWebSocket[] = [];
    const events: SourceEvent[] = [];
    const source = createSource(sockets);
    source.start((event) => events.push(event));
    const socket = sockets[0];
    if (socket === undefined) throw new Error('expected relay socket');
    socket.emit('open', new Event('open'));
    socket.emit('message', new MessageEvent('message', { data: snapshotFrame }));

    expect(events).toContainEqual({ kind: 'connection', phase: 'connected', detail: null });
    expect(events).toContainEqual({
      kind: 'snapshot',
      seq: 1,
      at: 100,
      context: { session: 'session1', foreground: 1, connection: 1 },
      state: {
        character: { name: 'Aria', hp: { current: 90, max: 100 }, mana: null, moves: null },
        target: null,
      },
    });
    source.stop();
  });

  it('emits transient received text without turning it into state', () => {
    const sockets: FakeWebSocket[] = [];
    const events: SourceEvent[] = [];
    const source = createSource(sockets);
    source.start((event) => events.push(event));
    const socket = sockets[0];
    if (socket === undefined) throw new Error('expected relay socket');

    socket.emit('message', new MessageEvent('message', { data: textFrame }));

    expect(events).toContainEqual({
      kind: 'text',
      context: { session: 'session1', foreground: 1, connection: 1 },
      at: 150,
      text: 'The ancient troll snarls.',
    });

    source.stop();
  });

  it('emits decode failures without emitting snapshots', () => {
    const sockets: FakeWebSocket[] = [];
    const events: SourceEvent[] = [];
    const source = createSource(sockets);
    source.start((event) => events.push(event));
    const socket = sockets[0];
    if (socket === undefined) throw new Error('expected relay socket');
    socket.emit('message', new MessageEvent('message', { data: '{"type":"snapshot"}' }));

    expect(events.some((event) => event.kind === 'protocol-error')).toBe(true);
    expect(events.some((event) => event.kind === 'snapshot')).toBe(false);
    source.stop();
  });

  it('closes a socket after a protocol violation', () => {
    const sockets: FakeWebSocket[] = [];
    const source = createSource(sockets);
    source.start(() => undefined);
    const socket = sockets[0];
    if (socket === undefined) throw new Error('expected relay socket');

    socket.emit('message', new MessageEvent('message', { data: '{"type":"snapshot"}' }));

    expect(socket.closed).toBe(true);
    source.stop();
  });

  it('closes and reconnects after a binary frame without applying state', () => {
    vi.useFakeTimers();
    const random = vi.spyOn(Math, 'random').mockReturnValue(0.5);
    try {
      const sockets: FakeWebSocket[] = [];
      const events: SourceEvent[] = [];
      const source = createSource(sockets);
      source.start((event) => events.push(event));
      const socket = sockets[0];
      if (socket === undefined) throw new Error('expected relay socket');

      socket.emit('message', new MessageEvent('message', { data: new ArrayBuffer(1) }));

      expect(socket.closed).toBe(true);
      expect(events).toContainEqual({
        kind: 'protocol-error',
        error: {
          code: 'invalid_field',
          path: '<frame>',
          message: 'expected a text WebSocket frame',
        },
      });
      expect(events.some((event) => event.kind === 'snapshot')).toBe(false);

      socket.emit('close', new Event('close'));
      vi.advanceTimersByTime(100);
      expect(sockets).toHaveLength(2);
      source.stop();
    } finally {
      random.mockRestore();
      vi.useRealTimers();
    }
  });

  it('silently ignores unknown message types', () => {
    const sockets: FakeWebSocket[] = [];
    const events: SourceEvent[] = [];
    const source = createSource(sockets);
    source.start((event) => events.push(event));
    const socket = sockets[0];
    if (socket === undefined) throw new Error('expected relay socket');
    const beforeFrame = events.length;
    socket.emit('message', new MessageEvent('message', { data: '{"type":"future","protocol":2,"at":1}' }));

    expect(events).toHaveLength(beforeFrame);
    expect(socket.closed).toBe(false);
    source.stop();
  });

  it('reconnects with backoff after close and stops retrying when stopped', () => {
    vi.useFakeTimers();
    const random = vi.spyOn(Math, 'random').mockReturnValue(0.5);
    try {
      const sockets: FakeWebSocket[] = [];
      const events: SourceEvent[] = [];
      const source = createSource(sockets);
      source.start((event) => events.push(event));
      const socket = sockets[0];
      if (socket === undefined) throw new Error('expected relay socket');
      socket.emit('close', new Event('close'));

      expect(events).toContainEqual({
        kind: 'connection',
        phase: 'reconnecting',
        detail: 'Relay connection closed.',
      });
      vi.advanceTimersByTime(100);
      expect(sockets).toHaveLength(2);
      source.stop();
      vi.advanceTimersByTime(1_000);
      expect(sockets).toHaveLength(2);
    } finally {
      random.mockRestore();
      vi.useRealTimers();
    }
  });

  it('ignores a Managed permission that arrives after stop and a fresh start', async () => {
    const retired = Promise.withResolvers<boolean>();
    const current = Promise.withResolvers<boolean>();
    const factory = vi.fn((url: string) => new FakeWebSocket(url));
    const source = new RelayStateSource({
      url: 'ws://127.0.0.1:8789/state',
      reconnect: { initialDelayMs: 100, maxDelayMs: 1_000, factor: 2 },
      webSocketFactory: factory,
      canConnect: vi.fn().mockReturnValueOnce(retired.promise).mockReturnValueOnce(current.promise),
    });
    source.start(vi.fn());
    source.stop();
    source.start(vi.fn());

    retired.resolve(true);
    await retired.promise;
    expect(factory).not.toHaveBeenCalled();
    current.resolve(true);
    await current.promise;
    expect(factory).toHaveBeenCalledExactlyOnceWith('ws://127.0.0.1:8789/state');
    source.stop();
  });

  it('lets a retired socket neither authenticate, deliver frames nor reconnect, then resumes freshly', () => {
    vi.useFakeTimers();
    try {
      const sockets: FakeWebSocket[] = [];
      const events: SourceEvent[] = [];
      const source = new RelayStateSource({
        url: 'wss://example.test/state',
        authenticationToken: 'pairing-token',
        reconnect: { initialDelayMs: 100, maxDelayMs: 1_000, factor: 2 },
        webSocketFactory: (url) => {
          const socket = new FakeWebSocket(url);
          sockets.push(socket);
          return socket;
        },
      });
      source.start((event) => events.push(event));
      const retired = sockets[0];
      if (retired === undefined) throw new Error('expected relay socket');
      source.stop();
      expect(retired.closed).toBe(true);
      const before = events.length;

      retired.emit('open', new Event('open'));
      retired.emit('message', new MessageEvent('message', { data: snapshotFrame }));
      retired.emit('message', new MessageEvent('message', { data: textFrame }));
      retired.emit('error', new Event('error'));
      retired.emit('close', new Event('close'));
      vi.advanceTimersByTime(10_000);
      expect(retired.sent).toEqual([]);
      expect(events).toHaveLength(before);
      expect(sockets).toEqual([retired]);

      source.start((event) => events.push(event));
      const resumed = sockets[1];
      if (resumed === undefined) throw new Error('expected a fresh relay socket');
      retired.emit('message', new MessageEvent('message', { data: snapshotFrame }));
      expect(events.some((event) => event.kind === 'snapshot')).toBe(false);
      resumed.emit('open', new Event('open'));
      expect(resumed.sent).toEqual([JSON.stringify({ type: 'auth', token: 'pairing-token' })]);
      source.stop();
    } finally {
      vi.useRealTimers();
    }
  });

  it('prefers a supplied diagnostic detail over the generic reconnect message', () => {
    const sockets: FakeWebSocket[] = [];
    const events: SourceEvent[] = [];
    const source = new RelayStateSource({
      url: 'ws://127.0.0.1:8787/state',
      reconnect: { initialDelayMs: 100, maxDelayMs: 1_000, factor: 2 },
      webSocketFactory: (url) => {
        const socket = new FakeWebSocket(url);
        sockets.push(socket);
        return socket;
      },
      diagnosticDetail: () => 'SSH tunnel unavailable.',
    });
    source.start((event) => events.push(event));
    const socket = sockets[0];
    if (socket === undefined) throw new Error('expected relay socket');
    socket.emit('close', new Event('close'));

    expect(events).toContainEqual({
      kind: 'connection',
      phase: 'reconnecting',
      detail: 'SSH tunnel unavailable.',
    });
    source.stop();
  });
});
