import { invoke } from '@tauri-apps/api/core';
import { get, readonly, writable } from 'svelte/store';

/**
 * Reads the desktop transport supervisor's diagnostic without exposing SSH,
 * process, or argv details to any component. Only `config.ts` calls this;
 * see `docs/architecture/objects/state-source.md` for the seam.
 */

type TunnelDiagnostic =
  | 'external'
  | 'direct'
  | 'external_port_in_use'
  | 'local_port_unavailable'
  | 'ssh_unavailable'
  | 'reconnecting'
  | 'live'
  | 'down';

interface TunnelStatus {
  readonly diagnostic: TunnelDiagnostic;
}

type NodeDiagnostic = 'starting' | 'owned' | 'local_port_unavailable' | 'spawn_unavailable' | 'down';

interface NodeStatus {
  readonly diagnostic: NodeDiagnostic;
}

export const GAMEPLAY_RETIREMENT_UNCONFIRMED = 'gameplay_retirement_unconfirmed';
export type RouteIssue =
  typeof GAMEPLAY_RETIREMENT_UNCONFIRMED | 'managed_port_occupied' | 'replacement_unavailable';

export const ROUTE_ISSUE_MESSAGES: Record<RouteIssue, string> = {
  gameplay_retirement_unconfirmed:
    'Imp could not confirm that the previous SSH tunnel stopped. Quit and reopen Imp before checking or saving connections.',
  managed_port_occupied:
    'The local SSH forwarding port (8789) is in use. Stop the other tunnel or application, then try again.',
  replacement_unavailable:
    'The saved connection could not start. Quit and reopen Imp to use the saved connection.',
};

export type RuntimeConnectionConfig = {
  readonly managedGameplay?: true;
  readonly routeIssue?: RouteIssue;
} & (
  | {
      readonly mode: 'local';
      readonly stateUrl: string | null;
      readonly authenticationToken: null;
    }
  | {
      readonly mode: 'direct';
      readonly stateUrl: string;
      readonly authenticationToken: string;
    }
  | {
      readonly mode: 'unconfigured' | 'unavailable';
      readonly stateUrl: null;
      readonly authenticationToken: null;
    }
);

export type ConnectionMode = 'external' | 'local' | 'managed' | 'direct';

interface SshDestination {
  readonly host: string;
  readonly username: string;
  readonly port?: number;
}

export interface ConnectionSettings {
  readonly mode: ConnectionMode;
  readonly sshTarget: string;
  readonly sshDestination?: SshDestination;
  readonly remoteUrl: string;
  readonly hasPairingToken: boolean;
}

export interface ConnectionSettingsState {
  readonly running: ConnectionSettings | null;
  readonly saved: ConnectionSettings | null;
  readonly pendingRestart: boolean;
  readonly routeIssue?: RouteIssue;
}

/**
 * Native result of one save-and-connect request. `refused` changed nothing;
 * after `activated`, `saved_not_activated`, or `stale` only a new page may consume or change settings.
 */
export type SaveOutcome =
  | {
      readonly outcome: 'activated' | 'unchanged' | 'restart_required';
      readonly settings: ConnectionSettingsState;
    }
  | {
      readonly outcome: 'saved_not_activated';
      readonly settings: ConnectionSettingsState;
      readonly error: RouteIssue;
    }
  | { readonly outcome: 'stale' }
  | { readonly outcome: 'refused'; readonly error: string };

export interface ConnectionSettingsUpdate {
  readonly mode: ConnectionMode;
  readonly sshTarget?: string;
  readonly sshDestination?: SshDestination;
  readonly remoteUrl?: string;
  /**
   * Omit to keep the saved Direct token for the same state endpoint.
   * Any supplied string, including an empty one, is validated as a replacement.
   */
  readonly pairingToken?: string;
  /** Direct only; native parses it and the renderer never displays or stores it. Exclusive with manual fields. */
  readonly connectionCode?: string;
}

export type ManagedCheckDestination =
  { readonly sshTarget: string } | { readonly sshDestination: SshDestination };

export type ManagedCheckResult =
  | 'invalid_destination'
  | 'ssh_unavailable'
  | 'live'
  | 'stale'
  | 'down'
  | 'no_usable_state'
  | 'host_verification'
  | 'authentication'
  | 'forwarding_unavailable'
  | 'invalid_protocol'
  | 'timeout'
  | 'cancelled'
  | 'connection_failed'
  | 'busy';

const checkPending = writable(false);
export const managedCheckPending = readonly(checkPending);
export const RETIREMENT_UNCONFIRMED = 'retirement_unconfirmed';
export const MANAGED_CHECK_RESTART_MESSAGE =
  'Imp could not confirm that a connection check stopped. Quit and reopen Imp before checking or saving connections.';
const checkRestartRequired = writable(false);
export const managedCheckRestartRequired = readonly(checkRestartRequired);
const gameplayRestartRequired = writable(false);
export const managedGameplayRestartRequired = readonly(gameplayRestartRequired);

type CheckOutcome =
  ManagedCheckResult | typeof RETIREMENT_UNCONFIRMED | typeof GAMEPLAY_RETIREMENT_UNCONFIRMED;

function recordRetirementFault(outcome: string): void {
  if (outcome === RETIREMENT_UNCONFIRMED) checkRestartRequired.set(true);
  if (outcome === GAMEPLAY_RETIREMENT_UNCONFIRMED) gameplayRestartRequired.set(true);
}
const MANAGED_CHECK_SEQUENCE_KEY = 'imp.managed-check-sequence';

const POLL_INTERVAL_MS = 2_000;
// The generation native code issued to this page at boot; only it may change settings.
let pageGeneration: number | null = null;

const DETAIL_BY_DIAGNOSTIC: Partial<Record<TunnelDiagnostic, string>> = {
  local_port_unavailable: 'Local forwarded port is unavailable.',
  ssh_unavailable: 'SSH tunnel unavailable.',
  reconnecting: 'Establishing SSH tunnel…',
};

const DETAIL_BY_NODE_DIAGNOSTIC: Partial<Record<NodeDiagnostic, string>> = {
  starting: 'Starting local Imp node…',
  local_port_unavailable: 'Local Imp node port is unavailable.',
  spawn_unavailable: 'Local Imp node could not start.',
  down: 'Local Imp node is down.',
};

function isTauriRuntime(): boolean {
  return '__TAURI_INTERNALS__' in globalThis;
}

/**
 * Boots this page against the native running route.
 *
 * Browser relay development has no native configuration. A missing or failed
 * bridge in the desktop build must not fall back to the development endpoint.
 */
export async function loadConnectionConfig(): Promise<RuntimeConnectionConfig> {
  pageGeneration = null;
  if (!isTauriRuntime()) {
    return {
      mode: import.meta.env.TAURI_ENV_PLATFORM === undefined ? 'local' : 'unavailable',
      stateUrl: null,
      authenticationToken: null,
    };
  }

  try {
    const { generation, ...config } = await invoke<RuntimeConnectionConfig & { readonly generation: number }>(
      'connection_config',
    );
    pageGeneration = Number.isSafeInteger(generation) ? generation : null;
    return config;
  } catch {
    return {
      mode: 'unavailable',
      stateUrl: null,
      authenticationToken: null,
    };
  }
}

/**
 * Returns editable native connection settings without exposing an existing
 * plaintext Direct-WSS pairing token.
 *
 * Browser/mock development has no native settings store, so it reports null
 * rather than invoking a Tauri command.
 */
export async function loadConnectionSettings(): Promise<ConnectionSettingsState | null> {
  if (!isTauriRuntime()) return null;

  return invoke<ConnectionSettingsState>('connection_settings');
}

/**
 * Saves native connection settings from this page. With `connect`, native code
 * may replace the running route, so the caller must already have retired its
 * consumer. A rejected promise means the outcome is unknown.
 */
export async function saveConnectionSettings(
  update: ConnectionSettingsUpdate,
  connect: boolean,
): Promise<SaveOutcome> {
  if (!isTauriRuntime()) {
    throw new Error('Native connection settings are unavailable outside Tauri.');
  }
  // Without a boot identity only a new page can learn what is running.
  if (pageGeneration === null) return { outcome: 'stale' };

  const result = await invoke<SaveOutcome>('save_connection_settings', {
    generation: pageGeneration,
    connect,
    update,
  });
  if (result.outcome === 'refused' || result.outcome === 'saved_not_activated') {
    recordRetirementFault(result.error);
  }
  return result;
}

/** Captures this page's boot identity before either Managed client can open a socket. */
export function managedGameplayGuard(): () => Promise<boolean> {
  const generation = pageGeneration;
  return async () => {
    if (generation === null || generation !== pageGeneration || !isTauriRuntime()) return false;
    try {
      const ready = await invoke<boolean>('managed_gameplay_ready', { generation });
      return ready === true && generation === pageGeneration;
    } catch {
      return false;
    }
  };
}

/** Replaces this page through the normal startup path; retire its consumer first. */
export function reloadPage(): void {
  globalThis.location.reload();
}

/**
 * Restores native check admission for a new page: a check started before a
 * reload keeps blocking checks and saves until it retires, and a retirement
 * fault stays visible. A page never clears a native fault.
 */
export async function restoreManagedCheckState(): Promise<void> {
  if (!isTauriRuntime()) return;
  checkPending.set(true);
  try {
    for (;;) {
      const state = await invoke<{
        readonly checkActive: boolean;
        readonly restartRequired: boolean;
        readonly gameplayRestartRequired?: boolean;
      }>('managed_check_state');
      if (state.restartRequired) checkRestartRequired.set(true);
      if (state.gameplayRestartRequired) gameplayRestartRequired.set(true);
      if (!state.checkActive) break;
    }
  } catch {
    // Native admission still refuses checks and saves; only this page's hint is missing.
  } finally {
    checkPending.set(false);
  }
}

export function startManagedRequest<T>(
  run: (requestId: number) => Promise<T>,
  failure: T,
  retirementOutcome: (result: T) => string | undefined,
): { requestId: number; result: Promise<T> } | null {
  if (!isTauriRuntime() || get(checkPending) || get(checkRestartRequired) || get(gameplayRestartRequired)) {
    return null;
  }

  const requestId = nextManagedRequestId();
  checkPending.set(true);
  const result = (async (): Promise<T> => {
    try {
      const outcome = await run(requestId);
      const retirement = retirementOutcome(outcome);
      if (retirement !== undefined) recordRetirementFault(retirement);
      return outcome;
    } catch {
      return failure;
    } finally {
      // Cancellation only signals the request; the original command reports its retirement outcome.
      checkPending.set(false);
    }
  })();
  return { requestId, result };
}

function nextManagedRequestId(): number {
  // Native stays up across WebView reloads; keep only the request counter in this session.
  const requestId = Number(sessionStorage.getItem(MANAGED_CHECK_SEQUENCE_KEY)) + 1;
  if (!Number.isSafeInteger(requestId) || requestId < 1) {
    throw new Error('Invalid Managed connection check sequence.');
  }
  sessionStorage.setItem(MANAGED_CHECK_SEQUENCE_KEY, String(requestId));
  return requestId;
}

export function checkManagedConnection(
  destination: ManagedCheckDestination,
): { requestId: number; result: Promise<CheckOutcome> } | null {
  return startManagedRequest<CheckOutcome>(
    (requestId) => invoke('check_managed_connection', { requestId, destination }),
    'connection_failed',
    (outcome) => outcome,
  );
}

export async function cancelManagedConnection(requestId: number): Promise<void> {
  await invoke<void>('cancel_managed_connection', { requestId });
}

/**
 * Starts polling the supervisor for the endpoint the HUD actually consumes.
 *
 * The same-host node is always supervised, but it is relevant to HUD
 * connectivity only in Local mode. Managed and External modes consume the
 * separate SSH endpoint instead.
 *
 * Returns a synchronous accessor for `RelaySourceOptions.diagnosticDetail`.
 */
export function watchConnectionDiagnostics(source: 'node' | 'tunnel'): () => string | null {
  if (!isTauriRuntime()) return () => null;

  const args = source === 'tunnel' && pageGeneration !== null ? { generation: pageGeneration } : undefined;
  let lastKnownDetail: string | null = null;
  const pollOnce = (): void => {
    const request =
      source === 'node'
        ? invoke<NodeStatus>('node_status').then(
            (status) => DETAIL_BY_NODE_DIAGNOSTIC[status.diagnostic] ?? null,
          )
        : invoke<TunnelStatus | null>('tunnel_status', args).then((status) =>
            status === null ? null : (DETAIL_BY_DIAGNOSTIC[status.diagnostic] ?? null),
          );

    request
      .then((detail) => {
        lastKnownDetail = detail;
      })
      .catch(() => {
        lastKnownDetail = null;
      });
  };

  pollOnce();
  setInterval(pollOnce, POLL_INTERVAL_MS);
  return () => lastKnownDetail;
}
