import { afterEach, describe, expect, it, vi } from 'vitest';
import { get } from 'svelte/store';

const invoke = vi.hoisted(() => vi.fn());

vi.mock('@tauri-apps/api/core', () => ({
  invoke,
}));

import {
  cancelManagedConnection,
  checkManagedConnection,
  loadConnectionConfig,
  loadConnectionSettings,
  managedCheckPending,
  saveConnectionSettings,
  watchConnectionDiagnostics,
} from '../src/lib/tunnel.ts';

function setTauriRuntime(enabled: boolean): void {
  if (enabled) {
    Object.defineProperty(globalThis, '__TAURI_INTERNALS__', {
      configurable: true,
      value: {},
    });
  } else {
    Reflect.deleteProperty(globalThis, '__TAURI_INTERNALS__');
  }
}

afterEach(() => {
  setTauriRuntime(false);
  invoke.mockReset();
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

describe('watchConnectionDiagnostics', () => {
  it('is a no-op outside Tauri: no polling, always null', () => {
    expect('__TAURI_INTERNALS__' in globalThis).toBe(false);

    const detail = watchConnectionDiagnostics('node');

    expect(detail()).toBeNull();
    expect(invoke).not.toHaveBeenCalled();
  });

  it('polls tunnel diagnostics for an SSH-backed consumer endpoint', async () => {
    vi.useFakeTimers();
    setTauriRuntime(true);

    invoke.mockImplementation((command: string) => {
      if (command === 'tunnel_status') {
        return Promise.resolve({ diagnostic: 'reconnecting' });
      }
      return Promise.reject(new Error(`unexpected command: ${command}`));
    });

    const detail = watchConnectionDiagnostics('tunnel');

    await vi.advanceTimersByTimeAsync(0);

    expect(detail()).toBe('Establishing SSH tunnel…');
    expect(invoke).toHaveBeenCalledWith('tunnel_status');
    expect(invoke).not.toHaveBeenCalledWith('node_status');
  });

  it('polls local-node diagnostics for a Local consumer endpoint', async () => {
    vi.useFakeTimers();
    setTauriRuntime(true);

    invoke.mockImplementation((command: string) => {
      if (command === 'node_status') {
        return Promise.resolve({ diagnostic: 'starting' });
      }
      return Promise.reject(new Error(`unexpected command: ${command}`));
    });

    const detail = watchConnectionDiagnostics('node');

    await vi.advanceTimersByTimeAsync(0);

    expect(detail()).toBe('Starting local Imp node…');
    expect(invoke).toHaveBeenCalledWith('node_status');
    expect(invoke).not.toHaveBeenCalledWith('tunnel_status');
  });
});

describe('native connection settings', () => {
  it('does not invoke native settings commands in browser development', async () => {
    expect(await loadConnectionSettings()).toBeNull();

    await expect(
      saveConnectionSettings(
        {
          mode: 'external',
        },
        true,
      ),
    ).rejects.toThrow('unavailable outside Tauri');

    expect(invoke).not.toHaveBeenCalled();
  });

  it('loads the renderer-safe settings projection from Tauri', async () => {
    setTauriRuntime(true);

    const settings = {
      mode: 'direct',
      sshTarget: '',
      remoteUrl: 'wss://imp.example/state',
      hasPairingToken: true,
    };
    invoke.mockResolvedValueOnce({ running: settings, saved: settings, pendingRestart: false });

    await expect(loadConnectionSettings()).resolves.toEqual({
      running: settings,
      saved: settings,
      pendingRestart: false,
    });

    expect(invoke).toHaveBeenCalledWith('connection_settings');
  });

  it('binds each save to the page generation from boot and returns the native outcome', async () => {
    setTauriRuntime(true);
    invoke.mockResolvedValueOnce({
      mode: 'local',
      stateUrl: null,
      authenticationToken: null,
      generation: 41,
    });
    // The renderer tuple keeps its shape; the generation stays inside the bridge.
    await expect(loadConnectionConfig()).resolves.toEqual({
      mode: 'local',
      stateUrl: null,
      authenticationToken: null,
    });

    const saved = {
      mode: 'managed',
      sshTarget: '',
      sshDestination: { host: 'mud.example.org', username: 'player' },
      remoteUrl: '',
      hasPairingToken: false,
    } as const;
    const outcome = { outcome: 'restart_required', settings: { running: null, saved, pendingRestart: true } };
    invoke.mockResolvedValueOnce(outcome);
    const update = { mode: 'managed', sshDestination: saved.sshDestination } as const;
    await expect(saveConnectionSettings(update, false)).resolves.toEqual(outcome);
    expect(invoke).toHaveBeenLastCalledWith('save_connection_settings', {
      generation: 41,
      connect: false,
      update,
    });

    // Omitting pairingToken preserves an existing Direct credential.
    invoke.mockResolvedValueOnce({ outcome: 'activated', settings: outcome.settings });
    await saveConnectionSettings({ mode: 'direct', remoteUrl: 'wss://new.example/state' }, true);
    expect(invoke).toHaveBeenLastCalledWith('save_connection_settings', {
      generation: 41,
      connect: true,
      update: { mode: 'direct', remoteUrl: 'wss://new.example/state' },
    });
  });

  it('asks for a new page instead of saving without a boot identity', async () => {
    // A fresh bridge has no boot identity; the shared instance may already hold one.
    vi.resetModules();
    const bridge = await import('../src/lib/tunnel.ts');
    setTauriRuntime(true);
    invoke.mockRejectedValueOnce(new Error('bridge failure'));
    await expect(bridge.loadConnectionConfig()).resolves.toMatchObject({ mode: 'unavailable' });
    await expect(bridge.saveConnectionSettings({ mode: 'local' }, true)).resolves.toEqual({
      outcome: 'stale',
    });
    expect(invoke).toHaveBeenCalledExactlyOnceWith('connection_config');
  });
});

describe('Managed connection check bridge', () => {
  it('does not start a diagnostic outside Tauri', () => {
    expect(checkManagedConnection({ sshTarget: 'configured-alias' })).toBeNull();
    expect(get(managedCheckPending)).toBe(false);
    expect(invoke).not.toHaveBeenCalled();
  });

  it('continues the session sequence and locks until the original command retires', async () => {
    setTauriRuntime(true);
    const sequence = new Map([['imp.managed-check-sequence', '950']]);
    vi.stubGlobal('sessionStorage', {
      getItem: (name: string) => sequence.get(name) ?? null,
      setItem: (name: string, value: string) => sequence.set(name, value),
    });
    const pending = Promise.withResolvers<string>();
    invoke
      .mockReturnValueOnce(pending.promise)
      .mockResolvedValueOnce(undefined)
      .mockResolvedValueOnce('live');

    const alias = { sshTarget: 'Configured.Alias' };
    const first = checkManagedConnection(alias)!;
    expect(first.requestId).toBe(951);
    expect(get(managedCheckPending)).toBe(true);
    expect(checkManagedConnection(alias)).toBeNull();
    await cancelManagedConnection(first.requestId);
    expect(get(managedCheckPending)).toBe(true);
    expect(invoke.mock.calls).toEqual([
      ['check_managed_connection', { requestId: 951, destination: alias }],
      ['cancel_managed_connection', { requestId: 951 }],
    ]);

    pending.resolve('cancelled');
    await expect(first.result).resolves.toBe('cancelled');
    expect(get(managedCheckPending)).toBe(false);

    const server = { sshDestination: { host: 'mud.fixture.invalid', username: 'player', port: 2222 } };
    const second = checkManagedConnection(server)!;
    await expect(second.result).resolves.toBe('live');
    expect(invoke).toHaveBeenLastCalledWith('check_managed_connection', {
      requestId: 952,
      destination: server,
    });
    expect(sequence).toEqual(new Map([['imp.managed-check-sequence', '952']]));
  });
});

it('latches a native save retirement fault and blocks subsequent checks and saves before IPC', async () => {
  // Exercise the app-lifetime latch in a fresh bridge without changing the shared test instance.
  vi.resetModules();
  const bridge = await import('../src/lib/tunnel.ts');
  setTauriRuntime(true);
  invoke.mockResolvedValueOnce({ mode: 'local', stateUrl: null, authenticationToken: null, generation: 1 });
  await bridge.loadConnectionConfig();
  const refused = { outcome: 'refused', error: 'retirement_unconfirmed' };
  invoke.mockResolvedValueOnce(refused);
  const update = { mode: 'managed', sshTarget: 'configured-alias' } as const;

  await expect(bridge.saveConnectionSettings(update, false)).resolves.toEqual(refused);
  expect(get(bridge.managedCheckRestartRequired)).toBe(true);
  expect(get(bridge.managedCheckPending)).toBe(false);
  expect(bridge.checkManagedConnection({ sshTarget: update.sshTarget })).toBeNull();
  await expect(bridge.saveConnectionSettings(update, false)).resolves.toEqual(refused);
  expect(invoke.mock.calls).toEqual([
    ['connection_config'],
    ['save_connection_settings', { generation: 1, connect: false, update }],
  ]);
});

it('restores a check that outlived a reload and keeps a native fault, never clearing it', async () => {
  // A fresh bridge stands for a new page: its admission hints start empty.
  vi.resetModules();
  const bridge = await import('../src/lib/tunnel.ts');
  setTauriRuntime(true);
  const retired = Promise.withResolvers<{ checkActive: boolean; restartRequired: boolean }>();
  invoke
    .mockResolvedValueOnce({ checkActive: true, restartRequired: false })
    .mockReturnValueOnce(retired.promise)
    .mockResolvedValueOnce({ checkActive: false, restartRequired: false });

  const restoring = bridge.restoreManagedCheckState();
  // The new page blocks checks and saves until native code reports the old check retired.
  expect(get(bridge.managedCheckPending)).toBe(true);
  expect(bridge.checkManagedConnection({ sshTarget: 'configured-alias' })).toBeNull();
  await vi.waitFor(() => expect(invoke).toHaveBeenCalledTimes(2));
  retired.resolve({ checkActive: false, restartRequired: true });
  await restoring;
  expect(get(bridge.managedCheckPending)).toBe(false);
  expect(get(bridge.managedCheckRestartRequired)).toBe(true);

  // A later report without the fault cannot clear what this page learned.
  await bridge.restoreManagedCheckState();
  expect(get(bridge.managedCheckRestartRequired)).toBe(true);
  expect(invoke.mock.calls).toEqual([
    ['managed_check_state'],
    ['managed_check_state'],
    ['managed_check_state'],
  ]);
});
