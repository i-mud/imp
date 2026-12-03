// Installed acceptance never loads this shim. Responses exercise the renderer's native IPC contract.
export function setupServerSetupBrowser() {
  const fixture = (window.serverSetupFixture = { requests: [] });
  const bridge = window.__TAURI_INTERNALS__;
  const invoke = bridge.invoke.bind(bridge);
  bridge.invoke = async (command, args) => {
    switch (command) {
      case 'server_setup_capability':
        return { available: true, version: '1.2.3', source: 'preseeded', archiveSha256: 'a'.repeat(64) };
      case 'probe_managed_server':
      case 'install_managed_server': {
        const { promise, resolve } = Promise.withResolvers();
        fixture.requests.push({ command, args: JSON.parse(JSON.stringify(args)), resolve });
        return promise;
      }
      default:
        return invoke(command, args);
    }
  };
}

const absent = {
  state: 'absent',
  version: 'none',
  direct: 'no',
  relay: 'inactive',
  feed: 'inactive',
  health: 'unchecked',
};
export const matchingServer = {
  state: 'present',
  version: '1.2.3',
  direct: 'no',
  relay: 'active',
  feed: 'active',
  health: 'ok',
};

export function serverReport(verdict, overrides = {}) {
  return {
    verdict,
    expectedVersion: '1.2.3',
    tfrc: 'present',
    lock: 'free',
    installation: absent,
    missing: [],
    warnings: [],
    lastAttempt: null,
    ...overrides,
  };
}

export function setupAttempt(overrides = {}) {
  return {
    id: '20261201T120000Z-00112233',
    state: 'installed',
    phase: 'done',
    reason: 'none',
    reportQuality: 'ok',
    transaction: 'completed',
    mutation: 'started',
    rollback: 'not_needed',
    capture: 'inserted',
    historicalVerification: 'yes',
    services: 'active',
    health: 'ok',
    manuallyResolved: null,
    historyBinding: 'matches_candidate',
    currentVerification: 'not_verified',
    discrepancy: 'none',
    ...overrides,
  };
}
