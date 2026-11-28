// Renderer half of scripts/test-direct-code-e2e.py. The clients are the real createRuntimeClients() output;
// only the Tauri IPC transport is replaced, and it returns runtime configs that the native store produced.
// WebSockets are real: TLS verification trusts only NODE_EXTRA_CA_CERTS (the disposable authority).
// Failure messages carry fixed labels only, because the configs hold pairing tokens.
import { afterAll, beforeAll, describe, inject, it, vi } from 'vitest';

import type { RuntimeConnectionConfig } from '../src/lib/tunnel.ts';

declare module 'vitest' {
  export interface ProvidedContext {
    directCodeRuntimeConfigs: Record<string, RuntimeConnectionConfig>;
  }
}

const native = vi.hoisted(() => ({ config: undefined as unknown }));
vi.mock('@tauri-apps/api/core', () => ({
  invoke: async (command: string) => {
    if (command !== 'connection_config') throw new Error('unexpected native command');
    return native.config;
  },
}));

import { createRuntimeClients } from '../src/lib/config.ts';
import type { SourceEvent } from '../src/lib/source/types.ts';

// Both servers publish the same context, so only the route can tell their state and actions apart.
const CONTEXT = { session: 'session1', foreground: 1, connection: 1 };
const SERVERS = {
  a: { relay: `ws://127.0.0.1:${process.env.IMP_E2E_RELAY_A}`, name: 'DirectE2E', hp: 37 },
  b: { relay: `ws://127.0.0.1:${process.env.IMP_E2E_RELAY_B}`, name: 'BravoE2E', hp: 52 },
} as const;
type Server = (typeof SERVERS)[keyof typeof SERVERS];
const stage = process.env.IMP_E2E_STAGE;

interface Frame {
  readonly type?: string;
  readonly id?: string;
  readonly command?: string;
  readonly context?: unknown;
  readonly state?: { readonly character?: { readonly name?: string } | null };
}

function ensure(condition: boolean, label: string): asserts condition {
  if (!condition) throw new Error(`DIRECT-E2E-FAIL ${label}`);
}

async function step(label: string, run: () => Promise<void>): Promise<void> {
  try {
    await run();
  } catch (error) {
    const known = error instanceof Error && error.message.startsWith('DIRECT-E2E-FAIL');
    throw known ? error : new Error(`DIRECT-E2E-FAIL ${label} (unexpected error)`);
  }
}

/** Every WSS socket the renderer opens and every frame it sends, which may hold tokens; never printed. */
const opened: { readonly url: string; readonly sent: string[] }[] = [];
const PlatformWebSocket = globalThis.WebSocket;
class RecordingWebSocket extends PlatformWebSocket {
  private readonly record: { readonly url: string; readonly sent: string[] };

  constructor(url: string | URL, protocols?: string | string[]) {
    super(url, protocols);
    this.record = { url: String(url), sent: [] };
    if (this.record.url.startsWith('wss:')) opened.push(this.record);
  }

  override send(data: Parameters<WebSocket['send']>[0]): void {
    this.record.sent.push(String(data));
    super.send(data);
  }
}

/** One relay WebSocket with an ordered inbox, so no frame is missed between send and wait. */
class Peer {
  readonly closed: Promise<void>;
  private readonly queue: Frame[] = [];
  private readonly waiters: Array<(frame: Frame) => void> = [];

  private readonly socket: WebSocket;

  private constructor(socket: WebSocket) {
    this.socket = socket;
    socket.addEventListener('message', (event) => {
      const frame = JSON.parse(String(event.data)) as Frame; // synthetic relay frames, shape fixed by protocol
      const waiter = this.waiters.shift();
      if (waiter) waiter(frame);
      else this.queue.push(frame);
    });
    const { promise, resolve } = Promise.withResolvers<void>();
    socket.addEventListener('close', () => resolve(), { once: true });
    this.closed = promise;
  }

  static open(server: Server, path: string): Promise<Peer> {
    const { promise, resolve, reject } = Promise.withResolvers<Peer>();
    const socket = new WebSocket(`${server.relay}${path}`);
    socket.addEventListener('open', () => resolve(new Peer(socket)), { once: true });
    socket.addEventListener('error', () => reject(new Error('DIRECT-E2E-FAIL relay socket')), { once: true });
    return promise;
  }

  send(frame: unknown): void {
    this.socket.send(JSON.stringify(frame));
  }

  next(): Promise<Frame> {
    const frame = this.queue.shift();
    if (frame !== undefined) return Promise.resolve(frame);
    const { promise, resolve } = Promise.withResolvers<Frame>();
    this.waiters.push(resolve);
    return promise;
  }

  close(): void {
    this.socket.close();
  }
}

const producers: Peer[] = [];

async function produce(server: Server): Promise<void> {
  const producer = await Peer.open(server, '/ingest');
  producers.push(producer);
  producer.send({ type: 'select', protocol: 2, context: CONTEXT, state: { character: null, target: null } });
  const character = { name: server.name, hp: { current: server.hp, max: 80 }, mana: null, moves: null };
  producer.send({ type: 'publish', protocol: 2, context: CONTEXT, state: { character, target: null } });
  // The relay has applied the state once a plain subscriber sees it; clients then get it as retained.
  const observer = await Peer.open(server, '/state');
  for (;;) {
    const frame = await observer.next();
    if (frame.type === 'snapshot' && frame.state?.character?.name === server.name) break;
  }
  observer.close();
}

beforeAll(async () => {
  vi.stubGlobal('__TAURI_INTERNALS__', {}); // selects the native-config path in createRuntimeClients
  vi.stubGlobal('WebSocket', RecordingWebSocket);
  await step('synthetic producers', async () => {
    for (const server of stage === 'issued' ? [SERVERS.a, SERVERS.b] : [SERVERS.b]) await produce(server);
  });
});

afterAll(() => {
  for (const producer of producers) producer.close();
});

async function consumerFor(server: Server): Promise<Peer> {
  const consumer = await Peer.open(server, '/action-consumer');
  consumer.send({ type: 'consumer', protocol: 2, context: CONTEXT });
  ensure((await consumer.next()).type === 'consumer-ready', 'consumer registration');
  return consumer;
}

/** Answers exactly one dispatch; resolves after the relay has unregistered and closed the consumer. */
async function serveOne(consumer: Peer): Promise<Frame> {
  const dispatch = await consumer.next();
  ensure(dispatch.type === 'dispatch', 'dispatch frame');
  consumer.send({ type: 'consumer-result', protocol: 2, id: dispatch.id, status: 'forwarded' });
  await consumer.closed;
  return dispatch;
}

async function clientsFor(config: RuntimeConnectionConfig) {
  native.config = config;
  const { source, actionSink } = await createRuntimeClients();
  ensure(source !== undefined && actionSink !== undefined, 'direct runtime was not created');
  return { source, actionSink };
}

/** Resolves with every event up to and including the first one `done` accepts. */
function until(
  source: { start(listener: (event: SourceEvent) => void): void },
  done: (event: SourceEvent) => boolean,
): Promise<SourceEvent[]> {
  const seen: SourceEvent[] = [];
  const { promise, resolve } = Promise.withResolvers<SourceEvent[]>();
  source.start((event) => {
    seen.push(event);
    if (done(event)) resolve(seen);
  });
  return promise;
}

const stateOf = (server: Server) => (event: SourceEvent) =>
  event.kind === 'snapshot' && event.state.character?.name === server.name;

const sameContext = (frame: Frame) => JSON.stringify(frame.context) === JSON.stringify(CONTEXT);

/** True when every recorded socket opened from `index` targets `config` and authenticates only with its token. */
function onlyRoute(index: number, config: RuntimeConnectionConfig): boolean {
  const sockets = opened.slice(index);
  const host = new URL(config.stateUrl!).host;
  return (
    sockets.length > 0 &&
    sockets.every(
      ({ url, sent }) =>
        new URL(url).host === host &&
        (sent.length === 0 || JSON.parse(sent[0]!).token === config.authenticationToken) &&
        sent.slice(1).every((frame) => JSON.parse(frame).type === 'action'),
    )
  );
}

async function authenticatedFlow(config: RuntimeConnectionConfig, thorough: boolean): Promise<void> {
  ensure(config.mode === 'direct', 'runtime config is not Direct');
  const { source, actionSink } = await clientsFor(config);
  try {
    const events = await until(source, stateOf(SERVERS.a));
    const snapshot = events.at(-1);
    ensure(
      events.some((event) => event.kind === 'hello'),
      'authenticated hello',
    );
    ensure(
      events.some((event) => event.kind === 'connection' && event.phase === 'connected'),
      'connected phase',
    );
    ensure(
      snapshot?.kind === 'snapshot' &&
        snapshot.state.character?.hp?.current === SERVERS.a.hp &&
        JSON.stringify(snapshot.context) === JSON.stringify(CONTEXT),
      'synthetic state with exact context',
    );

    const served = serveOne(await consumerFor(SERVERS.a));
    ensure((await actionSink.send(CONTEXT, 'e2e exact action')).status === 'forwarded', 'action result');
    const dispatched = await served;
    ensure(
      dispatched.command === 'e2e exact action' && sameContext(dispatched),
      'action dispatched with the exact command and context',
    );

    if (!thorough) return;
    // A second consumer proves the first action is not replayed and a wrong context is never dispatched:
    // the first dispatch it ever receives must be the next correct action.
    const second = await consumerFor(SERVERS.a);
    const other = { ...CONTEXT, connection: 2 };
    ensure((await actionSink.send(other, 'e2e wrong context')).status === 'rejected', 'wrong context');
    const servedSecond = serveOne(second);
    ensure((await actionSink.send(CONTEXT, 'e2e second action')).status === 'forwarded', 'second action');
    ensure((await servedSecond).command === 'e2e second action', 'no replay or wrong-context dispatch');
  } finally {
    source.stop();
  }
}

if (stage === 'issued') {
  describe('Direct connection-code runtime', () => {
    it('authenticates a code-derived config, receives state and sends exact actions once', async () => {
      await step('code scenario', () => authenticatedFlow(inject('directCodeRuntimeConfigs').code!, true));
    });

    it('works identically for manual setup', async () => {
      await step('manual scenario', () =>
        authenticatedFlow(inject('directCodeRuntimeConfigs').manual!, false),
      );
    });

    it('refuses a wrong token for state and for actions without dispatching', async () => {
      await step('wrong token scenario', async () => {
        const { code, wrongToken } = inject('directCodeRuntimeConfigs');
        const refused = await clientsFor(wrongToken!);
        const events = await until(
          refused.source,
          (event) => event.kind === 'connection' && event.phase === 'reconnecting',
        );
        refused.source.stop();
        ensure(
          events.every((event) => event.kind === 'connection' && event.phase !== 'connected'),
          'wrong token received state',
        );

        const served = serveOne(await consumerFor(SERVERS.a));
        ensure(
          (await refused.actionSink.send(CONTEXT, 'e2e refused action')).status === 'unknown',
          'refusal',
        );
        // The relay only sees the correct client's action: it is the consumer's first dispatch.
        const valid = await clientsFor(code!);
        ensure(
          (await valid.actionSink.send(CONTEXT, 'e2e after refusal')).status === 'forwarded',
          'valid action after refusal',
        );
        ensure((await served).command === 'e2e after refusal', 'refused action reached the consumer');
      });
    });

    it('switches a page from server A to B without carrying state, credentials or actions across', async () => {
      await step('live switch scenario', async () => {
        const { code: routeA, b: routeB } = inject('directCodeRuntimeConfigs');
        ensure(routeA?.mode === 'direct' && routeB?.mode === 'direct', 'switch runtimes are not Direct');
        const pageA = await clientsFor(routeA);
        const startA = opened.length;
        await until(pageA.source, stateOf(SERVERS.a));

        // Work admitted on page A settles on A, even after B has become the current route.
        const heldA = await consumerFor(SERVERS.a);
        const pendingA = pageA.actionSink.send(CONTEXT, 'e2e held on A');
        const dispatchA = await heldA.next();
        ensure(dispatchA.type === 'dispatch' && dispatchA.command === 'e2e held on A', 'held A dispatch');
        ensure(onlyRoute(startA, routeA), 'page A left server A or its credential');
        pageA.source.stop(); // Page A retires its consumer before the replacement page boots.

        const startB = opened.length;
        const pageB = await clientsFor(routeB);
        const eventsB = await until(pageB.source, stateOf(SERVERS.b));
        ensure(!eventsB.some(stateOf(SERVERS.a)), 'server A state reached page B');
        const servedB = serveOne(await consumerFor(SERVERS.b));
        ensure((await pageB.actionSink.send(CONTEXT, 'e2e after switch')).status === 'forwarded', 'B action');
        const dispatchB = await servedB;
        ensure(dispatchB.command === 'e2e after switch' && sameContext(dispatchB), 'B dispatch');

        heldA.send({ type: 'consumer-result', protocol: 2, id: dispatchA.id, status: 'forwarded' });
        ensure((await pendingA).status === 'forwarded', 'held A action did not settle on A');
        await heldA.closed;

        // No replay: B's next consumer sees only the next B action, never the held A action.
        const servedNext = serveOne(await consumerFor(SERVERS.b));
        ensure((await pageB.actionSink.send(CONTEXT, 'e2e second on B')).status === 'forwarded', 'B again');
        ensure((await servedNext).command === 'e2e second on B', 'replayed or misrouted action on B');
        ensure(onlyRoute(startB, routeB), 'page B left server B or its credential');
        pageB.source.stop();
      });
    });
  });
}

if (stage === 'rotated') {
  describe('Direct live replacement', () => {
    it('uses a same-endpoint replacement token while the replaced token is refused', async () => {
      await step('token replacement scenario', async () => {
        const { replaced, rotated } = inject('directCodeRuntimeConfigs');
        ensure(
          replaced?.stateUrl === rotated?.stateUrl &&
            replaced?.authenticationToken !== rotated?.authenticationToken,
          'not a same-endpoint token replacement',
        );
        const stale = await clientsFor(replaced!);
        const events = await until(
          stale.source,
          (event) => event.kind === 'connection' && event.phase === 'reconnecting',
        );
        stale.source.stop();
        ensure(
          events.every((event) => event.kind === 'connection' && event.phase !== 'connected'),
          'the replaced token received state',
        );

        const served = serveOne(await consumerFor(SERVERS.b));
        ensure(
          (await stale.actionSink.send(CONTEXT, 'e2e replaced token')).status === 'unknown',
          'the replaced token action was not refused',
        );
        const start = opened.length;
        const current = await clientsFor(rotated!);
        await until(current.source, stateOf(SERVERS.b));
        ensure(
          (await current.actionSink.send(CONTEXT, 'e2e replacement token')).status === 'forwarded',
          'replacement token action',
        );
        ensure(
          (await served).command === 'e2e replacement token',
          'the replaced token action was dispatched',
        );
        ensure(onlyRoute(start, rotated!), 'the replacement page used another endpoint or token');
        current.source.stop();
      });
    });

    it('keeps an unreachable replacement selected without falling back to an earlier server', async () => {
      await step('offline replacement scenario', async () => {
        const { offline } = inject('directCodeRuntimeConfigs');
        ensure(offline?.mode === 'direct', 'offline runtime is not Direct');
        const start = opened.length;
        const page = await clientsFor(offline);
        let attempts = 0;
        const events = await until(
          page.source,
          (event) => event.kind === 'connection' && event.phase === 'reconnecting' && ++attempts === 2,
        );
        page.source.stop();
        ensure(
          events.every((event) => event.kind === 'connection'),
          'the offline page received state',
        );
        ensure(
          (await page.actionSink.send(CONTEXT, 'e2e offline')).status === 'unknown',
          'an offline action was not uncertain',
        );
        const sockets = opened.slice(start);
        ensure(sockets.length >= 3, 'the offline page did not keep retrying its own endpoint');
        ensure(
          sockets.every(
            ({ url, sent }) => new URL(url).host === new URL(offline.stateUrl!).host && !sent.length,
          ),
          'the offline page contacted another endpoint or sent a credential',
        );
      });
    });
  });
}
