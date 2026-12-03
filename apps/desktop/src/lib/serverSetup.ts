import { invoke } from '@tauri-apps/api/core';

import {
  startManagedRequest,
  type GAMEPLAY_RETIREMENT_UNCONFIRMED,
  type ManagedCheckDestination,
  type ManagedCheckResult,
  type RETIREMENT_UNCONFIRMED,
} from './tunnel.ts';

export interface SetupCapability {
  readonly available: boolean;
  readonly version: string | null;
  readonly source: 'release' | 'preseeded' | null;
  readonly archiveSha256: string | null;
}

export type SetupVerdict =
  | 'eligible'
  | 'unsupported_account'
  | 'unsupported_platform'
  | 'missing_prerequisites'
  | 'unsafe_paths'
  | 'needs_recovery'
  | 'indeterminate'
  | 'existing_installation'
  | 'install_in_progress';

export interface ServerReport {
  readonly verdict: SetupVerdict;
  readonly expectedVersion: string;
  readonly tfrc: 'present' | 'absent';
  readonly lock: 'absent' | 'free' | 'held' | 'unsafe';
  readonly installation: {
    readonly state: 'absent' | 'present' | 'unknown';
    readonly version: string;
    readonly direct: 'yes' | 'no' | 'unknown';
    readonly relay: 'active' | 'inactive' | 'unknown';
    readonly feed: 'active' | 'inactive' | 'unknown';
    readonly health: 'ok' | 'failed' | 'unchecked';
  };
  readonly missing: readonly string[];
  readonly warnings: readonly ('low_disk' | 'linger_off' | 'linger_unknown')[];
  readonly lastAttempt: AttemptSummary | null;
}

export interface AttemptSummary {
  readonly id: string;
  readonly state:
    'installed' | 'installed_unverified' | 'failed_no_changes' | 'failed_rolled_back' | 'unresolved';
  readonly phase: 'download' | 'verify' | 'extract' | 'install' | 'post_verify' | null;
  readonly reason: string;
  readonly reportQuality: 'ok' | 'missing' | 'invalid' | 'not_reached' | 'unknown';
  readonly transaction: 'completed' | 'not_completed' | 'unknown';
  readonly mutation: 'none' | 'started' | 'unknown';
  readonly rollback: 'not_needed' | 'complete' | 'incomplete' | 'services_unconfirmed' | 'unknown';
  readonly capture: 'inserted' | 'present' | 'review_required' | 'unknown' | 'not_reached';
  readonly historicalVerification: 'yes' | 'no' | 'not_reached' | 'unknown';
  readonly services: 'active' | 'inactive' | 'not_reached' | 'unknown';
  readonly health: 'ok' | 'failed' | 'unchecked' | 'not_reached' | 'unknown';
  readonly manuallyResolved: boolean | null;
  readonly historyBinding: 'matches_candidate' | 'different_version' | 'different_digest' | 'unknown';
  readonly currentVerification: 'verified' | 'not_verified';
  readonly discrepancy:
    'none' | 'installation_absent' | 'installation_unknown' | 'version_mismatch' | 'unknown';
}

export type StartupRefusal =
  'symlink' | 'missing' | 'not_regular' | 'not_owned' | 'not_writable' | 'invalid_path';

export type SetupOutcome =
  | { readonly result: 'unavailable' }
  | { readonly result: 'command_unavailable' }
  | { readonly result: 'invalid_response' }
  | { readonly result: 'preseed_missing' }
  | { readonly result: 'stopped' }
  | {
      readonly result: 'failed';
      readonly reason:
        ManagedCheckResult | typeof RETIREMENT_UNCONFIRMED | typeof GAMEPLAY_RETIREMENT_UNCONFIRMED;
    }
  | { readonly result: 'server'; readonly report: ServerReport }
  | { readonly result: 'refused'; readonly report: ServerReport }
  | { readonly result: 'invalid_startup_file'; readonly reason: StartupRefusal }
  | { readonly result: 'attempt'; readonly report: ServerReport; readonly attempt: AttemptSummary };

export function serverSetupCapability(): Promise<SetupCapability> {
  return invoke('server_setup_capability');
}

function startSetupRequest(run: (requestId: number) => Promise<SetupOutcome>) {
  return startManagedRequest<SetupOutcome>(
    run,
    { result: 'failed', reason: 'connection_failed' },
    (outcome) => (outcome.result === 'failed' ? outcome.reason : undefined),
  );
}

export function probeManagedServer(destination: ManagedCheckDestination) {
  return startSetupRequest((requestId) => invoke('probe_managed_server', { requestId, destination }));
}

export function installManagedServer(destination: ManagedCheckDestination, startupFile: string) {
  return startSetupRequest((requestId) =>
    invoke('install_managed_server', { requestId, destination, startupFile }),
  );
}
