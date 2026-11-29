import { flushSync, mount, tick, unmount } from 'svelte';
import { afterEach, beforeEach, expect, it, vi } from 'vitest';
import type * as CoreApi from '@tauri-apps/api/core';
import type * as WindowApi from '@tauri-apps/api/window';
import type * as Tunnel from '../src/lib/tunnel.ts';

const native = vi.hoisted(() => ({
  invoke: vi.fn(),
  reload: vi.fn(),
  setSize: vi.fn().mockResolvedValue(undefined),
}));
vi.mock('@tauri-apps/api/core', async (importOriginal) => ({
  ...(await importOriginal<typeof CoreApi>()),
  invoke: native.invoke,
}));
vi.mock('@tauri-apps/api/app', () => ({ getVersion: async () => '0.0.0-fixture' }));
vi.mock('@tauri-apps/api/window', async (importOriginal) => ({
  ...(await importOriginal<typeof WindowApi>()),
  getCurrentWindow: () => ({ setSize: native.setSize }),
}));
// jsdom cannot navigate; the page replacement itself is the boundary under test.
vi.mock('../src/lib/tunnel.ts', async (importOriginal) => ({
  ...(await importOriginal<typeof Tunnel>()),
  reloadPage: native.reload,
}));

import App from '../src/App.svelte';
import { createRuntimeClients } from '../src/lib/config.ts';
import {
  restoreManagedCheckState,
  type ConnectionSettings,
  type RuntimeConnectionConfig,
  type SaveOutcome,
} from '../src/lib/tunnel.ts';

// Only browser sockets and native IPC are replaced; App, Hud, store, dialog and clients are real.
class FixtureSocket extends EventTarget {
  readonly send = vi.fn();
  readonly close = vi.fn();
  readonly url: string;
  constructor(url: string) {
    super();
    this.url = url;
    sockets.push(this);
  }
}

const sockets: FixtureSocket[] = [];
let app: object | undefined;

const TOKEN = 'x'.repeat(43);
const REPLACEMENT_TOKEN = 'A'.repeat(43);
const CONTEXT = { session: 'fixture', foreground: 1, connection: 1 };
const DIRECT: ConnectionSettings = {
  mode: 'direct',
  sshTarget: '',
  remoteUrl: 'wss://active.fixture.invalid/state',
  hasPairingToken: true,
};
const EXTERNAL: ConnectionSettings = {
  mode: 'external',
  sshTarget: '',
  remoteUrl: '',
  hasPairingToken: false,
};
const MANAGED_CONFIG: RuntimeConnectionConfig = {
  mode: 'local',
  stateUrl: 'ws://127.0.0.1:8789/state',
  authenticationToken: null,
  managedGameplay: true,
};
const MANAGED: ConnectionSettings = { ...EXTERNAL, mode: 'managed', sshTarget: 'avatar' };
const DIRECT_CONFIG: RuntimeConnectionConfig = {
  mode: 'direct',
  stateUrl: DIRECT.remoteUrl,
  authenticationToken: TOKEN,
};
const CHANGED = 'Connection settings changed on disk. Restart Imp before saving again.';

beforeEach(() => {
  vi.stubGlobal('WebSocket', FixtureSocket);
  vi.stubGlobal(
    'ResizeObserver',
    class {
      observe() {}
      disconnect() {}
    },
  );
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  // Diagnostic polling never touches a relay; keep its interval out of the test process.
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
  localStorage.setItem('imp.display-mode', 'expanded');
  localStorage.setItem('imp.actions', JSON.stringify([{ id: 'look', label: 'Look', command: 'look' }]));
});

afterEach(async () => {
  if (app) await unmount(app);
  app = undefined;
  sockets.splice(0);
  document.body.replaceChildren();
  localStorage.clear();
  sessionStorage.clear();
  vi.unstubAllGlobals();
  vi.useRealTimers();
  native.invoke.mockReset();
  native.reload.mockReset();
});

function serve(
  config: RuntimeConnectionConfig,
  running: ConnectionSettings | null,
  save: (args: Record<string, unknown>) => Promise<SaveOutcome> | SaveOutcome,
  generation = 5,
): void {
  native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) => {
    switch (command) {
      case 'connection_config':
        return { ...config, generation };
      case 'connection_settings':
        return { running, saved: running, pendingRestart: false };
      case 'managed_gameplay_ready':
        return args?.generation === generation;
      case 'tunnel_status':
        return { diagnostic: 'external' };
      case 'save_connection_settings':
        return save(args!);
    }
    throw new Error(`Unexpected native command: ${command}`);
  });
}

async function boot(): Promise<void> {
  const runtime = await createRuntimeClients();
  flushSync(() => {
    app = mount(App, { target: document.body, props: runtime });
  });
  await settle();
}

async function settle(): Promise<void> {
  await tick();
  flushSync();
}

async function click(selector: string): Promise<void> {
  const element = document.querySelector<HTMLElement>(selector);
  if (!element) throw new Error(`Missing control: ${selector}`);
  flushSync(() => element.click());
  await settle();
}

async function input(name: string, value: string): Promise<void> {
  const field = document.querySelector<HTMLInputElement>(`input[name="${name}"]`)!;
  flushSync(() => {
    field.value = value;
    field.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await settle();
}

async function openManager(): Promise<void> {
  await click('[aria-label="Settings"]');
  await click('[data-connection-manager-trigger]');
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('input[name="client-location"]')).not.toBeNull();
  });
}

async function chooseExternal(): Promise<void> {
  await click('input[name="client-location"][value="remote"]');
  const advanced = document.querySelector<HTMLDetailsElement>('.connection-dialog details')!;
  if (!advanced.open) await click('.connection-dialog summary');
  await click('input[name="remote-method"][value="external"]');
}

function frame(socket: FixtureSocket, message: Record<string, unknown>): void {
  flushSync(() =>
    socket.dispatchEvent(new MessageEvent('message', { data: JSON.stringify({ protocol: 2, ...message }) })),
  );
}

function snapshot(socket: FixtureSocket, name: string, seq = 1): void {
  frame(socket, {
    type: 'snapshot',
    seq,
    at: 100,
    context: CONTEXT,
    state: { character: { name, hp: { current: 90, max: 100 }, mana: null, moves: null }, target: null },
  });
}

/** Opens and authenticates a Direct state socket and delivers one character. */
function connectState(socket: FixtureSocket, name: string): void {
  flushSync(() => socket.dispatchEvent(new Event('open')));
  frame(socket, { type: 'hello', at: 100, relay: { name: 'fixture', version: '1' } });
  snapshot(socket, name);
}

const saves = () => native.invoke.mock.calls.filter(([command]) => command === 'save_connection_settings');
const submitButton = () =>
  document.querySelector<HTMLButtonElement>('.connection-dialog button[type="submit"]');
const alertText = () => document.querySelector('.connection-dialog [role="alert"]')?.textContent;

/** Switching away from Direct removes its credential only after explicit confirmation. */
async function saveExternalFromDirect(): Promise<void> {
  await chooseExternal();
  await click('.connection-dialog button[type="submit"]');
  await click('button[aria-describedby="discard-direct-warning"]');
}

it('retires the running consumer before a Direct endpoint switch and then only replaces the page', async () => {
  const committed = Promise.withResolvers<SaveOutcome>();
  let retiredFirst = false;
  serve(DIRECT_CONFIG, DIRECT, () => {
    retiredFirst = sockets[0]!.close.mock.calls.length === 1;
    return committed.promise;
  });
  await boot();
  const state = sockets[0]!;
  connectState(state, 'Alpha');
  expect(document.body.textContent).toContain('Alpha');

  await openManager();
  const replacement = 'wss://replacement.fixture.invalid/state';
  await input('direct-url', replacement);
  await input('direct-token', REPLACEMENT_TOKEN);
  expect(submitButton()?.textContent?.trim()).toBe('Save and connect');
  await click('.connection-dialog button[type="submit"]');
  await vi.waitFor(() => expect(saves()).toHaveLength(1));
  expect(saves()[0]).toEqual([
    'save_connection_settings',
    {
      generation: 5,
      connect: true,
      update: { mode: 'direct', remoteUrl: replacement, pairingToken: REPLACEMENT_TOKEN },
    },
  ]);
  expect(retiredFirst).toBe(true);
  const sent = state.send.mock.calls.length;

  // While native code commits, the retired socket's late frames and closure reach nothing.
  snapshot(state, 'LateAlpha', 2);
  frame(state, { type: 'text', context: CONTEXT, at: 101, text: 'late line' });
  flushSync(() => state.dispatchEvent(new Event('close')));
  expect(sockets).toEqual([state]);

  committed.resolve({
    outcome: 'activated',
    settings: { running: DIRECT, saved: DIRECT, pendingRestart: false },
  });
  await vi.waitFor(() => expect(native.reload).toHaveBeenCalledOnce());
  await settle();
  // The page is now only waiting to be replaced: busy, silent and without a new consumer.
  expect(submitButton()?.disabled).toBe(true);
  expect(sockets).toEqual([state]);
  expect(state.send).toHaveBeenCalledTimes(sent);
  expect(state.close).toHaveBeenCalledOnce();
  expect(document.body.textContent).not.toContain(REPLACEMENT_TOKEN);
});

it('resumes the same route after a definitive refusal without stale context or late frames', async () => {
  serve(DIRECT_CONFIG, DIRECT, () => ({ outcome: 'refused', error: CHANGED }));
  await boot();
  const state = sockets[0]!;
  connectState(state, 'Alpha');

  await openManager();
  await saveExternalFromDirect();
  await vi.waitFor(() => expect(alertText()).toBe(CHANGED));
  expect(saves()).toEqual([
    ['save_connection_settings', { generation: 5, connect: true, update: { mode: 'external' } }],
  ]);
  expect(native.reload).not.toHaveBeenCalled();
  expect(state.close).toHaveBeenCalledOnce();
  // The definitive refusal restarted the same route on a fresh socket.
  expect(sockets.map((socket) => socket.url)).toEqual([DIRECT.remoteUrl, DIRECT.remoteUrl]);
  const resumed = sockets[1]!;

  snapshot(state, 'LateAlpha', 2);
  await click('[aria-label="Close connection settings"]');
  await click('[aria-label="Close settings"]');
  expect(document.body.textContent).not.toContain('LateAlpha');
  // The retained character is not actionable until the resumed connection supplies a context.
  await click('button[aria-label="Look"]');
  expect(document.querySelector('.action-feedback')?.textContent).toBe('No current MUD game context.');
  expect(sockets).toEqual([state, resumed]);

  connectState(resumed, 'Alpha');
  expect(resumed.send).toHaveBeenCalledExactlyOnceWith(JSON.stringify({ type: 'auth', token: TOKEN }));
  await click('button[aria-label="Look"]');
  expect(sockets).toHaveLength(3);
  expect(sockets[2]!.url).toBe('wss://active.fixture.invalid/action');
  flushSync(() => sockets[2]!.dispatchEvent(new Event('open')));
  expect(sockets[2]!.send).toHaveBeenLastCalledWith(
    JSON.stringify({ type: 'action', protocol: 2, context: CONTEXT, command: 'look' }),
  );
});

it('refuses Save and connect while an action is pending and saves nothing', async () => {
  serve(DIRECT_CONFIG, DIRECT, () => ({ outcome: 'refused', error: CHANGED }));
  await boot();
  const state = sockets[0]!;
  connectState(state, 'Alpha');
  await click('button[aria-label="Look"]');
  const action = sockets[1]!;
  flushSync(() => action.dispatchEvent(new Event('open')));
  expect(action.send).toHaveBeenCalledTimes(2);

  await openManager();
  await saveExternalFromDirect();
  expect(alertText()).toBe('Wait for the current action to finish, then save again.');
  expect(saves()).toHaveLength(0);
  expect(state.close).not.toHaveBeenCalled();
  expect(action.close).not.toHaveBeenCalled();
  // No action control exists while the manager is open.
  expect(document.querySelector('button[aria-label="Look"]')).toBeNull();

  frame(action, { type: 'action-result', status: 'forwarded', detail: null });
  await settle();
  // A refused save needs fresh confirmation before the credential can be removed.
  await click('.connection-dialog button[type="submit"]');
  await click('button[aria-describedby="discard-direct-warning"]');
  await vi.waitFor(() => expect(saves()).toHaveLength(1));
  expect(action.send).toHaveBeenCalledTimes(2);
});

it.each(['lost reply', 'stale page', 'failed reload', 'saved not activated'] as const)(
  'never resumes the old consumer after a %s',
  async (failure) => {
    serve(DIRECT_CONFIG, DIRECT, () => {
      if (failure === 'lost reply') throw new Error('IPC reply lost');
      if (failure === 'saved not activated') {
        return {
          outcome: 'saved_not_activated',
          settings: { running: null, saved: EXTERNAL, pendingRestart: true },
          error: 'replacement_unavailable',
        };
      }
      return failure === 'stale page'
        ? { outcome: 'stale' }
        : { outcome: 'activated', settings: { running: EXTERNAL, saved: EXTERNAL, pendingRestart: false } };
    });
    if (failure === 'failed reload') {
      native.reload.mockImplementation(() => {
        throw new Error('navigation blocked');
      });
    }
    await boot();
    const state = sockets[0]!;
    connectState(state, 'Alpha');

    await openManager();
    await saveExternalFromDirect();
    await vi.waitFor(() => expect(native.reload).toHaveBeenCalledOnce());
    await settle();
    expect(state.close).toHaveBeenCalledOnce();
    expect(sockets).toEqual([state]);
    expect(submitButton()?.disabled).toBe(true);
    const expectedMessage =
      failure === 'failed reload'
        ? 'Imp could not reload the HUD. Quit and reopen Imp.'
        : failure === 'saved not activated'
          ? 'The saved connection could not start. Quit and reopen Imp to use the saved connection.'
          : undefined;
    expect(alertText()).toBe(expectedMessage);
    flushSync(() =>
      document
        .querySelector('.connection-dialog form')!
        .dispatchEvent(new Event('submit', { cancelable: true })),
    );
    await settle();
    expect(saves()).toHaveLength(1);
  },
);

it('retires the old consumer on stale even when an equivalent save did not pause it first', async () => {
  serve(
    { mode: 'local', stateUrl: 'ws://127.0.0.1:8789/state', authenticationToken: null },
    EXTERNAL,
    () => ({ outcome: 'stale' }),
  );
  await boot();
  const state = sockets[0]!;
  connectState(state, 'External');
  await openManager();
  await click('.connection-dialog button[type="submit"]');
  await vi.waitFor(() => expect(native.reload).toHaveBeenCalledOnce());

  expect(saves()).toEqual([
    ['save_connection_settings', { generation: 5, connect: false, update: { mode: 'external' } }],
  ]);
  expect(state.close).toHaveBeenCalledOnce();
  expect(sockets).toEqual([state]);
});

it.each(['restart_required', 'unchanged'] as const)(
  'retires the page on %s with an unconfirmed gameplay retirement',
  async (outcome) => {
    const paused = outcome === 'restart_required';
    const committed = Promise.withResolvers<SaveOutcome>();
    serve(
      paused
        ? DIRECT_CONFIG
        : { mode: 'local', stateUrl: MANAGED_CONFIG.stateUrl, authenticationToken: null },
      paused ? DIRECT : EXTERNAL,
      () => committed.promise,
    );
    await boot();
    const state = sockets[0]!;
    let closesAtReload = 0;
    native.reload.mockImplementation(() => {
      closesAtReload = state.close.mock.calls.length;
    });

    await openManager();
    if (paused) await saveExternalFromDirect();
    else await click('.connection-dialog button[type="submit"]');
    expect(saves().map(([, args]) => args.connect)).toEqual([paused]);
    expect(state.close).toHaveBeenCalledTimes(paused ? 1 : 0);

    const routeIssue = 'gameplay_retirement_unconfirmed';
    committed.resolve({
      outcome,
      settings: { running: null, saved: EXTERNAL, pendingRestart: paused, routeIssue },
    });
    await committed.promise;
    await settle();
    expect(native.reload).toHaveBeenCalledOnce();
    expect(closesAtReload).toBe(1);
    expect(sockets).toEqual([state]);
    expect(submitButton()?.disabled).toBe(true);

    await unmount(app!);
    serve(
      { mode: 'unavailable', stateUrl: null, authenticationToken: null, routeIssue },
      null,
      () => {
        throw new Error('Unexpected save');
      },
      6,
    );
    await boot();
    expect(sockets).toEqual([state]);
    expect(document.body.textContent).toContain(
      'Imp could not confirm that the previous SSH tunnel stopped.',
    );
  },
);

it.each([
  ['External', EXTERNAL, { mode: 'local', stateUrl: MANAGED_CONFIG.stateUrl, authenticationToken: null }],
  ['Managed alias', MANAGED, MANAGED_CONFIG],
  [
    'Managed server',
    {
      ...MANAGED,
      sshTarget: '',
      sshDestination: { host: 'mud.fixture.invalid', username: 'player', port: 2222 },
    },
    MANAGED_CONFIG,
  ],
] satisfies [string, ConnectionSettings, RuntimeConnectionConfig][])(
  'does not suspend the %s consumer for an equivalent save',
  async (_, running, config) => {
    serve(config, running, () => ({
      outcome: 'unchanged',
      settings: { running, saved: running, pendingRestart: false },
    }));
    await boot();
    await vi.waitFor(() => expect(sockets).toHaveLength(1));
    const state = sockets[0]!;

    await openManager();
    await click('.connection-dialog button[type="submit"]');
    await vi.waitFor(() => expect(document.querySelector('.saved-message')).not.toBeNull());
    expect(document.querySelector('.saved-message')?.textContent).toContain(
      'Saved. Imp is already using this connection.',
    );
    expect(saves().map(([, args]) => args.connect)).toEqual([false]);
    expect(sockets).toEqual([state]);
    expect(state.close).not.toHaveBeenCalled();
    expect(native.reload).not.toHaveBeenCalled();
  },
);

it('briefly reconnects the same Direct route when an equivalent save has to be confirmed natively', async () => {
  serve(DIRECT_CONFIG, DIRECT, () => ({
    outcome: 'unchanged',
    settings: { running: DIRECT, saved: DIRECT, pendingRestart: false },
  }));
  await boot();
  const state = sockets[0]!;
  connectState(state, 'Alpha');

  await openManager();
  // Only native code can compare the stored credential, so the consumer pauses until it answers.
  await click('.connection-dialog button[type="submit"]');
  await vi.waitFor(() => expect(document.querySelector('.saved-message')).not.toBeNull());
  expect(saves()).toEqual([
    [
      'save_connection_settings',
      { generation: 5, connect: true, update: { mode: 'direct', remoteUrl: DIRECT.remoteUrl } },
    ],
  ]);
  expect(state.close).toHaveBeenCalledOnce();
  expect(sockets.map((socket) => socket.url)).toEqual([DIRECT.remoteUrl, DIRECT.remoteUrl]);
  expect(native.reload).not.toHaveBeenCalled();
});

it('stops a retired reconnect timer before the route changes', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  const committed = Promise.withResolvers<SaveOutcome>();
  serve(DIRECT_CONFIG, DIRECT, () => committed.promise);
  await boot();
  const state = sockets[0]!;
  // The old route fails and schedules a reconnect.
  flushSync(() => state.dispatchEvent(new Event('close')));

  await openManager();
  await saveExternalFromDirect();
  await vi.waitFor(() => expect(saves()).toHaveLength(1));
  vi.advanceTimersByTime(60_000);
  expect(sockets).toEqual([state]);
  committed.resolve({
    outcome: 'activated',
    settings: { running: EXTERNAL, saved: EXTERNAL, pendingRestart: false },
  });
  await vi.waitFor(() => expect(native.reload).toHaveBeenCalledOnce());
  vi.advanceTimersByTime(60_000);
  expect(sockets).toEqual([state]);
});

it('connects a first Local setup by replacing the page instead of asking for a restart', async () => {
  serve({ mode: 'unconfigured', stateUrl: null, authenticationToken: null }, null, () => ({
    outcome: 'activated',
    settings: {
      running: { mode: 'local', sshTarget: '', remoteUrl: '', hasPairingToken: false },
      saved: { mode: 'local', sshTarget: '', remoteUrl: '', hasPairingToken: false },
      pendingRestart: false,
    },
  }));
  await boot();
  await click('[data-connection-setup-trigger]');
  await vi.waitFor(() => {
    flushSync();
    expect(document.querySelector('input[name="client-location"][value="local"]')).not.toBeNull();
  });
  await click('input[name="client-location"][value="local"]');
  expect(submitButton()?.textContent?.trim()).toBe('Save and connect');
  await click('.connection-dialog button[type="submit"]');
  await vi.waitFor(() => expect(native.reload).toHaveBeenCalledOnce());
  expect(saves()).toEqual([
    ['save_connection_settings', { generation: 5, connect: true, update: { mode: 'local' } }],
  ]);
  expect(document.body.textContent).not.toContain('Restart Imp');
  expect(sockets).toHaveLength(0);
});

it('checks readiness on Managed reconnect and on each action, without replaying across a live switch', async () => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  const denied = Promise.withResolvers<boolean>();
  const actionGate = Promise.withResolvers<boolean>();
  const readiness = vi
    .fn()
    .mockReturnValueOnce(denied.promise)
    .mockResolvedValueOnce(true)
    .mockReturnValueOnce(actionGate.promise);
  serve(MANAGED_CONFIG, MANAGED, () => ({
    outcome: 'activated',
    settings: { running: EXTERNAL, saved: EXTERNAL, pendingRestart: false },
  }));
  const invoke = native.invoke.getMockImplementation()!;
  native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) =>
    command === 'managed_gameplay_ready' ? readiness(args) : invoke(command, args),
  );
  await boot();
  expect(readiness).toHaveBeenCalledExactlyOnceWith({ generation: 5 });
  expect(sockets).toHaveLength(0);
  denied.resolve(false);
  await vi.advanceTimersByTimeAsync(0);
  expect(sockets).toHaveLength(0);
  await vi.advanceTimersByTimeAsync(1_000);
  expect(readiness).toHaveBeenCalledTimes(2);
  const state = sockets[0]!;
  expect(state.url).toBe(MANAGED_CONFIG.stateUrl);
  connectState(state, 'Managed');
  await click('button[aria-label="Look"]');
  expect(readiness).toHaveBeenCalledTimes(3);
  expect(sockets).toEqual([state]);

  await openManager();
  await chooseExternal();
  await click('.connection-dialog button[type="submit"]');
  expect(saves()).toHaveLength(0);
  expect(alertText()).toBe('Wait for the current action to finish, then save again.');
  expect(state.close).not.toHaveBeenCalled();
  actionGate.resolve(false);
  await vi.advanceTimersByTimeAsync(0);
  await click('.connection-dialog button[type="submit"]');
  await vi.waitFor(() => expect(native.reload).toHaveBeenCalledOnce());
  expect(state.close).toHaveBeenCalledOnce();
  expect(saves()).toEqual([
    ['save_connection_settings', { generation: 5, connect: true, update: { mode: 'external' } }],
  ]);
  expect(sockets).toEqual([state]);

  await unmount(app!);
  serve(
    { mode: 'local', stateUrl: MANAGED_CONFIG.stateUrl, authenticationToken: null },
    EXTERNAL,
    () => {
      throw new Error('Unexpected save');
    },
    6,
  );
  await boot();
  expect(sockets).toHaveLength(2);
  snapshot(state, 'Retired', 2);
  expect(document.body.textContent).not.toContain('Retired');
  await click('button[aria-label="Look"]');
  expect(document.querySelector('.action-feedback')?.textContent).toBe('No current MUD game context.');
  expect(sockets).toHaveLength(2);
  expect(readiness).toHaveBeenCalledTimes(3);
});

it.each([
  ['managed_port_occupied', 'The local SSH forwarding port (8789) is in use.', false],
  ['gameplay_retirement_unconfirmed', 'Imp could not confirm that the previous SSH tunnel stopped.', true],
  ['replacement_unavailable', 'The saved connection could not start.', false],
] as const)(
  'shows an unavailable route with %s and never opens its Managed port',
  async (issue, message, blocked) => {
    serve(
      {
        mode: 'unavailable',
        stateUrl: null,
        authenticationToken: null,
        managedGameplay: true,
        routeIssue: issue,
      },
      null,
      () => {
        throw new Error('Unexpected save');
      },
    );
    const invoke = native.invoke.getMockImplementation()!;
    native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) =>
      command === 'connection_settings'
        ? { running: null, saved: MANAGED, pendingRestart: true, routeIssue: issue }
        : invoke(command, args),
    );
    await boot();
    expect(sockets).toHaveLength(0);
    expect(native.invoke).not.toHaveBeenCalledWith('managed_gameplay_ready', expect.anything());
    expect(document.body.textContent).toContain(message);
    await click('[data-connection-setup-trigger]');
    await vi.waitFor(() => expect(alertText()).toContain(message));
    expect(submitButton()?.disabled).toBe(blocked);
    expect(
      document.querySelector('button[name="check-managed-connection"]')?.getAttribute('aria-disabled'),
    ).toBe(blocked ? 'true' : null);
  },
);

it('restores a native retirement fault on a new page before it can check or save', async () => {
  serve(DIRECT_CONFIG, DIRECT, () => {
    throw new Error('a faulted page saved');
  });
  const invoke = native.invoke.getMockImplementation()!;
  native.invoke.mockImplementation(async (command: string, args?: Record<string, unknown>) =>
    command === 'managed_check_state' ? { checkActive: false, restartRequired: true } : invoke(command, args),
  );
  await restoreManagedCheckState();
  await boot();
  expect(sockets.map((socket) => socket.url)).toEqual([DIRECT.remoteUrl]);
  const warning = document.querySelector('.connection-check-warning');
  expect(warning?.textContent).toContain('Quit and reopen Imp before checking or saving connections.');

  await openManager();
  expect(document.querySelector('#managed-check-restart-required')).not.toBeNull();
  expect(document.querySelector('#connection-route-issue')).toBeNull();
  expect(submitButton()?.disabled).toBe(true);
  flushSync(() =>
    document
      .querySelector('.connection-dialog form')!
      .dispatchEvent(new Event('submit', { cancelable: true })),
  );
  await settle();
  expect(saves()).toHaveLength(0);
});
