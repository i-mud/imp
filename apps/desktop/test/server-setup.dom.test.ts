import { flushSync, mount, tick, unmount } from 'svelte';
import { fromStore, writable } from 'svelte/store';
import { afterEach, expect, it, vi } from 'vitest';

const invoke = vi.hoisted(() => vi.fn());
vi.mock('@tauri-apps/api/core', () => ({ invoke }));

import ConnectionDialog from '../src/components/ConnectionDialog.svelte';
import type {
  AttemptSummary,
  ServerReport,
  SetupCapability,
  SetupOutcome,
  StartupRefusal,
} from '../src/lib/serverSetup.ts';
import type { ConnectionSettings, ConnectionSettingsState, ManagedCheckResult } from '../src/lib/tunnel.ts';
import { waitForDomTransition } from './dom-transition.ts';

const CAPABILITY = 'server_setup_capability';
const PROBE = 'probe_managed_server';
const INSTALL = 'install_managed_server';
const CHECK = 'check_managed_connection';
const CANCEL = 'cancel_managed_connection';
const ENTRY = 'Set up Imp on this server';
const INSTALL_LABEL = 'Install on server';
const SAVE = 'Save and connect';
const VERSION = '0.13.0';
const LOGIN = { host: 'mud.example.test', username: 'player', port: 2222 };
const SAVED: ConnectionSettings = {
  mode: 'managed',
  sshTarget: '',
  sshDestination: LOGIN,
  remoteUrl: '',
  hasPairingToken: false,
};
const CANDIDATE: SetupCapability = {
  available: true,
  version: VERSION,
  source: 'preseeded',
  archiveSha256: 'a'.repeat(64),
};
const RELEASE: SetupCapability = { ...CANDIDATE, source: 'release' };
const CURRENT: ServerReport['installation'] = {
  state: 'present',
  version: VERSION,
  direct: 'no',
  relay: 'active',
  feed: 'active',
  health: 'ok',
};
const INSTALLED: AttemptSummary = {
  id: '20261203T100000Z-00000001',
  state: 'installed',
  phase: null,
  reason: 'none',
  reportQuality: 'ok',
  transaction: 'completed',
  mutation: 'started',
  rollback: 'not_needed',
  capture: 'inserted',
  historicalVerification: 'yes',
  services: 'active',
  health: 'ok',
  manuallyResolved: false,
  historyBinding: 'matches_candidate',
  currentVerification: 'verified',
  discrepancy: 'none',
};
const TF_CONFIRMATIONS = [
  /^I checked which TinyFugue program/,
  /^That program is TinyFugue 5\.2\.4 or later/,
  /^That build is GMCP-capable/,
  /^That build includes the quote-readiness correction/,
  /^My GMCP login works/,
  /^I know which startup file/,
];

function report(overrides: Partial<ServerReport> = {}): ServerReport {
  return {
    verdict: 'eligible',
    expectedVersion: VERSION,
    tfrc: 'present',
    lock: 'absent',
    installation: {
      state: 'absent',
      version: 'none',
      direct: 'no',
      relay: 'inactive',
      feed: 'inactive',
      health: 'unchecked',
    },
    missing: [],
    warnings: [],
    lastAttempt: null,
    ...overrides,
  };
}

function probeReport(overrides?: Partial<ServerReport>): SetupOutcome {
  return { result: 'server', report: report(overrides) };
}

function installAttempt(changes: Partial<AttemptSummary> = {}, facts: Partial<ServerReport> = {}) {
  const attempt = { ...INSTALLED, ...changes };
  return {
    result: 'attempt' as const,
    attempt,
    report: report({
      verdict: 'existing_installation',
      lock: 'held',
      installation: CURRENT,
      ...facts,
      lastAttempt: attempt,
    }),
  };
}

const mounted: object[] = [];
const deferred: (() => void)[] = [];

function pending<T>(fallback: T) {
  const barrier = Promise.withResolvers<T>();
  deferred.push(() => barrier.resolve(fallback));
  return barrier;
}

afterEach(async () => {
  for (const component of mounted.splice(0)) await unmount(component);
  for (const resolve of deferred.splice(0)) resolve();
  await settle();
  document.body.replaceChildren();
  invoke.mockReset();
  vi.unstubAllGlobals();
  sessionStorage.clear();
  vi.restoreAllMocks();
});

async function setup({
  saved = SAVED,
  capability = RELEASE,
}: {
  saved?: ConnectionSettings | null;
  capability?: SetupCapability;
} = {}) {
  vi.stubGlobal('__TAURI_INTERNALS__', {});
  vi.spyOn(document, 'hasFocus').mockReturnValue(true);
  const responses: Record<string, unknown> = {
    [CAPABILITY]: capability,
    [PROBE]: probeReport(),
    [INSTALL]: installAttempt(),
    [CHECK]: 'down',
    [CANCEL]: null,
  };
  invoke.mockImplementation(async (command: string) => {
    if (!Object.hasOwn(responses, command)) throw new Error(`Unexpected IPC ${command}`);
    return responses[command];
  });
  const settingsStore = writable<ConnectionSettingsState>({ saved, running: saved, pendingRestart: false });
  const settings = fromStore(settingsStore);
  const onsave = vi.fn().mockResolvedValue(true);
  const onclose = vi.fn();
  const target = document.createElement('div');
  document.body.append(target);
  flushSync(() =>
    mounted.push(
      mount(ConnectionDialog, {
        target,
        props: {
          get settings() {
            return settings.current;
          },
          loadError: null,
          saveError: null,
          onsave,
          onclose,
        },
      }),
    ),
  );
  await settle();
  return { settingsStore, onsave, onclose, responses };
}

function requests(command: string) {
  return invoke.mock.calls.filter(([name]) => name === command).map(([, args]) => args);
}

function button(label: string): HTMLButtonElement | undefined {
  return [...document.querySelectorAll('button')].find((item) => item.textContent?.trim() === label);
}

function control(label: string | RegExp, type: 'radio' | 'checkbox'): HTMLInputElement {
  const input = [...document.querySelectorAll<HTMLInputElement>(`input[type="${type}"]`)].find((item) => {
    const name = [...(item.labels ?? [])].map((node) => node.textContent).join(' ');
    const normal = name.trim().replace(/\s+/g, ' ');
    return typeof label === 'string' ? normal === label : label.test(normal);
  });
  if (!input) throw new Error(`Missing ${type}: ${label}`);
  return input;
}

function body(): string {
  return document.body.textContent!.replace(/\s+/g, ' ').trim();
}

function available(label: string): boolean {
  const item = button(label);
  return !!item && !item.disabled && item.getAttribute('aria-disabled') !== 'true';
}

function link(label: RegExp): HTMLAnchorElement | undefined {
  return [...document.querySelectorAll('a')].find((item) => label.test(item.textContent?.trim() ?? ''));
}

async function settle(): Promise<void> {
  await tick();
  flushSync();
}

async function click(element: string | HTMLElement): Promise<void> {
  const target = typeof element === 'string' ? button(element) : element;
  if (!target) throw new Error(`Missing button: ${element}`);
  target.focus();
  flushSync(() => target.click());
  await settle();
}

async function input(target: HTMLInputElement | HTMLTextAreaElement, value: string): Promise<void> {
  flushSync(() => {
    target.value = value;
    target.dispatchEvent(new Event('input', { bubbles: true }));
  });
  await settle();
}

function field(name: string): HTMLInputElement {
  return document.querySelector<HTMLInputElement>(`input[name="${name}"]`)!;
}

function consent(): HTMLInputElement {
  return control(/^I approve these changes on/, 'checkbox');
}

async function open(signal: AbortSignal): Promise<void> {
  await waitForDomTransition(() => available(ENTRY), signal);
  await click(ENTRY);
  await waitForDomTransition(() => available('Check this server'), signal);
}

async function probe(
  signal: AbortSignal,
  result: () => boolean = () => body().includes('Imp can be set up here'),
) {
  await click(button('Check again') ? 'Check again' : 'Check this server');
  await waitForDomTransition(result, signal);
}

async function qualify(path = '~/tfrc'): Promise<void> {
  for (const label of TF_CONFIRMATIONS) await click(control(label, 'checkbox'));
  await click(control(path, 'radio'));
  await click(consent());
  expect(available(INSTALL_LABEL)).toBe(true);
}

it('offers guided setup proactively only after a valid Managed SSH destination is entered', async ({
  signal,
}) => {
  const { onsave } = await setup({ saved: null });
  expect(button(ENTRY)).toBeUndefined();
  await click(document.querySelector<HTMLInputElement>('input[name="client-location"][value="remote"]')!);
  await click(document.querySelector<HTMLInputElement>('input[name="remote-method"][value="managed"]')!);
  expect(available(ENTRY)).toBe(false);
  await input(field('ssh-host'), LOGIN.host);
  expect(available(ENTRY)).toBe(false);
  await input(field('ssh-username'), LOGIN.username);
  await input(field('ssh-port'), String(LOGIN.port));
  await open(signal);
  expect(document.activeElement?.textContent?.trim()).toBe(ENTRY);
  expect(document.activeElement?.tagName).toBe('H3');
  expect(body()).toMatch(/read-only check of this server.+doesn.t change anything/i);
  expect(requests(PROBE)).toEqual([]);
  expect(requests(CHECK)).toEqual([]);
  await probe(signal);
  expect(document.activeElement?.textContent?.trim()).toBe('What Imp found');
  expect(requests(PROBE)).toEqual([
    { requestId: expect.any(Number), destination: { sshDestination: LOGIN } },
  ]);
  expect(requests(INSTALL)).toEqual([]);
  expect(onsave).not.toHaveBeenCalled();
  await click('Back');
  expect(document.activeElement).toBe(button(ENTRY));
  expect(field('ssh-host').value).toBe(LOGIN.host);
  expect(field('ssh-username').value).toBe(LOGIN.username);
  expect(field('ssh-port').value).toBe(String(LOGIN.port));
});

it('keeps existing Managed Check and Save working without a bound artifact', async ({ signal }) => {
  const { onsave, responses } = await setup({
    capability: { available: false, version: null, source: null, archiveSha256: null },
  });
  responses[CHECK] = 'live';
  await waitForDomTransition(() => available('Check connection'), signal);
  await click(ENTRY);
  await waitForDomTransition(() => body().includes('doesn’t include a server bundle'), signal);
  expect(link(/Manual installation guide/i)).toBeDefined();
  expect(available('Check this server')).toBe(false);
  await click('Back');
  expect(document.activeElement).toBe(button(ENTRY));
  await click('Check connection');
  await waitForDomTransition(() => body().includes('reported live state'), signal);
  expect(onsave).not.toHaveBeenCalled();
  await click(SAVE);
  expect(onsave).toHaveBeenCalledExactlyOnceWith({ mode: 'managed', sshDestination: LOGIN });
  expect(requests(PROBE)).toEqual([]);
  expect(requests(INSTALL)).toEqual([]);
});

it('shows the conditional setup hint only for forwarding or connection failure', async ({ signal }) => {
  const { responses } = await setup();
  const statuses = [
    ['forwarding_unavailable', /SSH could not reach/i, true],
    ['host_verification', /verify the server/i, false],
    ['connection_failed', /Could not check the connection/i, true],
    ['authentication', /sign-in failed/i, false],
    ['ssh_unavailable', /OpenSSH is unavailable/i, false],
    ['invalid_destination', /Check the server login/i, false],
    ['live', /reported live state/i, false],
    ['stale', /reported stale state/i, false],
    ['down', /feed is down/i, false],
    ['no_usable_state', /No usable state/i, false],
    ['invalid_protocol', /not a supported Imp state feed/i, false],
    ['timeout', /check timed out/i, false],
    ['cancelled', /check cancelled/i, false],
    ['busy', /Another connection check/i, false],
  ] as const satisfies readonly [ManagedCheckResult, RegExp, boolean][];
  for (const [result, message, hinted] of statuses) {
    responses[CHECK] = result;
    await click('Check connection');
    await waitForDomTransition(() => message.test(body()), signal);
    expect(
      /If Imp isn.t installed on this server yet, choose Set up Imp on this server/.test(body()),
      result,
    ).toBe(hinted);
  }
  expect(requests(PROBE)).toEqual([]);
  expect(requests(INSTALL)).toEqual([]);
});

it('requires six independent confirmations and approval of the exact destination and startup file', async ({
  signal,
}) => {
  const { onsave, settingsStore } = await setup();
  await open(signal);
  await probe(signal);
  expect(document.querySelector('input[name="setup-startup-file"]:checked')).toBeNull();
  expect(available(INSTALL_LABEL)).toBe(false);
  expect(
    [...document.querySelectorAll('a')].filter((item) => item.textContent?.trim() === 'How to check'),
  ).toHaveLength(6);
  expect(body()).toMatch(/version number alone/i);
  for (const label of TF_CONFIRMATIONS) {
    expect(control(label, 'checkbox').checked).toBe(false);
    await click(control(label, 'checkbox'));
  }
  const startupChoices = ['~/.tfrc', '~/tfrc', 'Another file'];
  expect(startupChoices.map((label) => control(label, 'radio').checked)).toEqual([false, false, false]);
  expect(available(INSTALL_LABEL)).toBe(false);
  await click(control('~/tfrc', 'radio'));
  expect(consent().checked).toBe(false);
  expect(available(INSTALL_LABEL)).toBe(false);
  expect(body()).toContain(`${LOGIN.username}@${LOGIN.host}:${LOGIN.port}`);
  for (const item of [
    '~/tfrc',
    'GitHub',
    VERSION,
    '~/.local/share/imp',
    '~/.config/imp',
    '~/.local/state/imp',
    '~/.local/bin',
    '~/.config/systemd/user',
    '~/.imp-provision',
    'imp-relay',
    'imp-feed',
    'sudo',
    '/load ~/.config/imp/capture.tf',
    'backup',
  ]) {
    expect(body()).toContain(item);
  }
  expect(body()).toMatch(/(?:known|trust).+(?:server|host)/i);
  expect(body()).toMatch(/independent publisher signature/i);
  expect(body()).toMatch(/(?:stop waiting|lose the connection).+server may keep installing/i);
  expect(body()).toMatch(/(?:doesn.t|won.t|no).{0,70}Direct/i);
  await click(consent());
  for (const label of TF_CONFIRMATIONS) {
    await click(control(label, 'checkbox'));
    expect(available(INSTALL_LABEL), label.source).toBe(false);
    await click(control(label, 'checkbox'));
    if (!consent().checked) await click(consent());
    expect(available(INSTALL_LABEL), label.source).toBe(true);
  }
  expect(requests(INSTALL)).toEqual([]);
  expect(requests(CHECK)).toEqual([]);
  expect(onsave).not.toHaveBeenCalled();
  settingsStore.subscribe((settings) => expect(settings.saved).toEqual(SAVED))();
});

it('retains the actual custom file bytes and requires a fresh probe and new consent after an edit', async ({
  signal,
}) => {
  const { responses } = await setup();
  responses[PROBE] = probeReport({ tfrc: 'absent', warnings: ['low_disk', 'linger_off'] });
  await open(signal);
  await probe(signal);
  expect(document.querySelector('input[name="setup-startup-file"]:checked')).toBeNull();
  expect(body()).toMatch(/home filesystem.+low/i);
  for (const label of TF_CONFIRMATIONS) await click(control(label, 'checkbox'));
  await click(control('Another file', 'radio'));
  const path = document.querySelector('textarea')!;
  expect(path.labels?.[0]?.textContent?.trim()).toBe('Startup file path');
  expect(
    [...document.querySelectorAll('input[name="setup-startup-file"]')].map((item) =>
      item.parentElement?.textContent?.trim(),
    ),
  ).toEqual(['~/tfrc', 'Another file']);
  for (const value of ['relative/path', '~/startup\tfile', '~/startup\nfile', '/' + 'é'.repeat(512)]) {
    await input(path, value);
    expect(available(INSTALL_LABEL)).toBe(false);
    expect(path.getAttribute('aria-invalid')).toBe('true');
    expect(body()).toMatch(/1024|1,024|control character|begin with|start with/i);
  }
  // This is exactly 1024 UTF-8 bytes, not 1024 code points.
  await input(path, '/' + 'é'.repeat(511) + 'x');
  await click(consent());
  expect(available(INSTALL_LABEL)).toBe(true);
  const actual = `~/MUD launch/Åria's "$(profile)";.tf`;
  await input(path, actual);
  expect(available(INSTALL_LABEL)).toBe(false);
  expect(requests(PROBE)).toHaveLength(1);
  expect(requests(INSTALL)).toEqual([]);
  await click('Check this server again');
  await waitForDomTransition(() => {
    const approval = [...document.querySelectorAll<HTMLInputElement>('input[type="checkbox"]')].at(-1);
    return !!approval && !approval.disabled && approval.labels?.[0]?.textContent?.includes(actual) === true;
  }, signal);
  expect(consent().checked).toBe(false);
  await click(consent());
  await click(INSTALL_LABEL);
  expect(requests(INSTALL)).toEqual([
    { requestId: expect.any(Number), destination: { sshDestination: LOGIN }, startupFile: actual },
  ]);
});

it('continues through an explicit Managed Check then Save without certifying live gameplay', async ({
  signal,
}) => {
  const { onsave } = await setup({
    saved: { mode: 'managed', sshTarget: 'mud-alias', remoteUrl: '', hasPairingToken: false },
  });
  await open(signal);
  await probe(signal);
  await qualify('~/.tfrc');
  expect(consent().labels?.[0]?.textContent).toContain('mud-alias');
  await click(INSTALL_LABEL);
  await waitForDomTransition(() => available('Continue'), signal);
  expect(requests(INSTALL)).toEqual([
    { requestId: expect.any(Number), destination: { sshTarget: 'mud-alias' }, startupFile: '~/.tfrc' },
  ]);
  expect(body()).toMatch(/capture line added.+~\/\.tfrc.+backup/i);
  expect(body()).toMatch(/before.+login/i);
  expect(body()).toMatch(/(?:your|intended) character.+vitals/i);
  const ladder = [...document.querySelectorAll('details')].find(
    (item) => item.querySelector('summary')?.textContent?.trim() === 'Setup progress',
  );
  await click(ladder!.querySelector('summary')!);
  expect(
    [...ladder!.querySelectorAll('li')].map((item) => item.textContent?.trim().replace(/\s+/g, ' ')),
  ).toEqual([
    'SSH sign-in and server command — Confirmed',
    'Fresh installation admitted — Confirmed',
    'Installation transaction completed — Confirmed',
    'Matching installed runtime verified — Confirmed',
    'TinyFugue capture line — Confirmed in installer report',
    expect.stringMatching(/^User services active and relay healthy — (?:Observed on server|Confirmed)$/),
    'Check connection from this PC — Not checked here',
    'Save and connect — Not applied by setup',
    'Intended character’s live vitals — Your confirmation needed',
  ]);
  expect(onsave).not.toHaveBeenCalled();
  expect(requests(CHECK)).toEqual([]);
  await click('Continue');
  await waitForDomTransition(() => /reachable through SSH; waiting for TinyFugue/i.test(body()), signal);
  expect(requests(CHECK)).toEqual([
    { requestId: expect.any(Number), destination: { sshTarget: 'mud-alias' } },
  ]);
  expect(document.activeElement).toBe(button('Check connection'));
  expect(onsave).not.toHaveBeenCalled();
  await click(SAVE);
  expect(onsave).toHaveBeenCalledExactlyOnceWith({ mode: 'managed', sshTarget: 'mud-alias' });
});

const READINESS = [
  ['root account', { verdict: 'unsupported_account' }, /(?:not root|instead of root)/i, /TinyFugue/i],
  [
    'unsupported platform',
    { verdict: 'unsupported_platform' },
    /Debian 12.+Ubuntu 24\.04.+x86_64/i,
    /manual/i,
  ],
  [
    'missing tools and user services',
    { verdict: 'missing_prerequisites', missing: ['curl', 'user_manager'] },
    /curl/,
    /(?:systemd|user services).+(?:administrator|aren.t available|unavailable)/i,
  ],
  [
    'unsafe path',
    { verdict: 'unsafe_paths', lock: 'unsafe' },
    /(?:permissions|symbolic link|symlink)/i,
    /(?:ACL|administrator|recovery)/i,
  ],
  [
    'indeterminate inspection',
    { verdict: 'indeterminate', installation: { ...CURRENT, state: 'unknown', version: 'invalid' } },
    /(?:couldn.t|cannot|could not).{0,55}(?:determine|confirm|inspect)|indeterminate/i,
    /(?:ACL|systemd|recovery)/i,
  ],
  [
    'unresolved',
    {
      verdict: 'needs_recovery',
      lastAttempt: {
        ...INSTALLED,
        state: 'unresolved',
        currentVerification: 'not_verified',
        transaction: 'unknown',
        rollback: 'unknown',
        capture: 'unknown',
        reportQuality: 'unknown',
        reason: 'unknown',
        historyBinding: 'unknown',
        historicalVerification: 'unknown',
        health: 'unknown',
        services: 'unknown',
        mutation: 'unknown',
      },
    },
    /previous.+attention|needs recovery|unresolved/i,
    /recover/i,
  ],
  [
    'active shared lock',
    {
      verdict: 'install_in_progress',
      lock: 'held',
      lastAttempt: {
        ...INSTALLED,
        state: 'unresolved',
        phase: 'install',
        currentVerification: 'not_verified',
        transaction: 'unknown',
        mutation: 'unknown',
        rollback: 'unknown',
        capture: 'unknown',
        reason: 'unknown',
        reportQuality: 'unknown',
        historicalVerification: 'unknown',
        services: 'unknown',
        health: 'unknown',
        historyBinding: 'unknown',
      },
    },
    /install.+(?:running|in progress)|(?:common|installation) lock.+held/i,
    /shared lock doesn.t identify which installer holds it.+phase of the last recorded guided attempt/i,
  ],
] as const satisfies readonly [string, Partial<ServerReport>, RegExp, RegExp][];

it.for(READINESS)(
  'explains %s without granting write access',
  async ([, facts, message, nextStep], { signal }) => {
    const { responses, onsave } = await setup();
    responses[PROBE] = probeReport(facts);
    await open(signal);
    await probe(signal, () => message.test(body()));
    expect(body()).toMatch(nextStep);
    expect(available(INSTALL_LABEL)).toBe(false);
    expect(available('Continue')).toBe(false);
    expect(requests(INSTALL)).toEqual([]);
    expect(onsave).not.toHaveBeenCalled();
  },
);

it.for([
  ['matching installation', CURRENT, /Imp 0\.13\.0 is installed|0\.13\.0.+already installed/i],
  ['different version', { ...CURRENT, version: '0.12.0' }, /0\.12\.0.+0\.13\.0.+(?:upgrad|downgrad)/i],
  ['retained Direct state', { ...CURRENT, direct: 'yes' }, /Direct.+(?:won.t change|unchanged|leave)/i],
] as const)('leaves %s detection-only', async ([, installation, message], { signal }) => {
  const { responses } = await setup();
  responses[PROBE] = probeReport({ verdict: 'existing_installation', installation });
  await open(signal);
  await probe(signal, () => message.test(body()));
  expect(available('Continue')).toBe(true);
  expect(available(INSTALL_LABEL)).toBe(false);
  expect(body()).not.toMatch(
    /public (?:route|gateway).+(?:reachable|active)|(?:reachable|active).+public (?:route|gateway)/i,
  );
  expect(requests(INSTALL)).toEqual([]);
});

it.for([
  ['symlink', /(?:symbolic link|symlink).+(?:points|target)/i],
  ['missing', /(?:doesn.t exist|not found|could not be found|missing)/i],
  ['not_regular', /(?:regular file|not a file)/i],
  ['not_owned', /(?:owner|owned)/i],
  ['not_writable', /(?:writab|permission)/i],
  ['invalid_path', /(?:absolute|path|1,024)/i],
] as const satisfies readonly [StartupRefusal, RegExp][])(
  'explains the native startup-file refusal %s and requires new approval',
  async ([reason, message], { signal }) => {
    const { responses } = await setup();
    responses[INSTALL] = { result: 'invalid_startup_file', reason } satisfies SetupOutcome;
    await open(signal);
    await probe(signal);
    await qualify();
    await click(INSTALL_LABEL);
    await waitForDomTransition(() => available('Check again') && message.test(body()), signal);
    expect(requests(PROBE)).toHaveLength(2);
    const refusedApproval = document.querySelector<HTMLInputElement>('.approval input');
    expect(refusedApproval === null || refusedApproval.disabled).toBe(true);
    expect(available(INSTALL_LABEL)).toBe(false);
    expect(available('Continue')).toBe(false);
    expect(requests(INSTALL)).toHaveLength(1);
  },
);

it.for([
  [
    'command unavailable',
    { result: 'command_unavailable' },
    /couldn.t run the server check command.+(?:Linux login|administrator)/i,
  ],
  [
    'malformed response',
    { result: 'invalid_response' },
    /complete, valid setup response.+check the server again/i,
  ],
  ['host key', { result: 'failed', reason: 'host_verification' }, /(?:verify|trust).+host key/i],
  [
    'authentication',
    { result: 'failed', reason: 'authentication' },
    /(?:key|agent).+(?:prompts|noninteractive)|without prompts/i,
  ],
  ['network', { result: 'failed', reason: 'connection_failed' }, /(?:network|reachable|reach the server)/i],
  [
    'OpenSSH missing',
    { result: 'failed', reason: 'ssh_unavailable' },
    /OpenSSH.+(?:unavailable|install|enable)/i,
  ],
  [
    'native slot busy',
    { result: 'failed', reason: 'busy' },
    /another.+(?:running|finishes)|operation.+progress/i,
  ],
] as const satisfies readonly [string, SetupOutcome, RegExp][])(
  'explains a read-only check failure: %s',
  async ([, outcome, message], { signal }) => {
    const { responses } = await setup();
    responses[PROBE] = outcome;
    await open(signal);
    await probe(signal, () => message.test(body()) && available('Check again'));
    expect(available(INSTALL_LABEL)).toBe(false);
    expect(available('Continue')).toBe(false);
    expect(requests(INSTALL)).toEqual([]);
  },
);

it('tells candidate players how to recover a missing same-build archive without a release fallback', async ({
  signal,
}) => {
  const { responses } = await setup({ capability: CANDIDATE });
  responses[INSTALL] = { result: 'preseed_missing' } satisfies SetupOutcome;
  await open(signal);
  await probe(signal);
  await qualify();
  expect(body()).toContain('~/.imp-provision/incoming');
  expect(body()).not.toMatch(/download(?:ed|ing)? from (?:the )?official GitHub release/i);
  await click(INSTALL_LABEL);
  await waitForDomTransition(() => /test build needs its matching bundle.+incoming/i.test(body()), signal);
  expect(body()).toContain('The installation did not start');
  expect(requests(PROBE)).toHaveLength(2);
  expect(requests(INSTALL)).toHaveLength(1);
  expect(available('Continue')).toBe(false);
});

it.for([
  ['hook already present', { capture: 'present' }, /already.+~\/tfrc|~\/tfrc.+already/i],
  ['hook needs review', { capture: 'review_required' }, /didn.t add.+~\/tfrc/i],
  [
    'missing report',
    { reportQuality: 'missing', capture: 'unknown', historyBinding: 'unknown', discrepancy: 'unknown' },
    /couldn.t confirm.+~\/tfrc/i,
  ],
  [
    'invalid report',
    { reportQuality: 'invalid', capture: 'unknown', historyBinding: 'unknown', discrepancy: 'unknown' },
    /couldn.t confirm.+~\/tfrc/i,
  ],
] as const satisfies readonly [string, Partial<AttemptSummary>, RegExp][])(
  'separates transaction, capture and report evidence for %s',
  async ([, changes, message], { signal }) => {
    const { responses } = await setup();
    responses[INSTALL] = installAttempt(changes, { warnings: ['linger_unknown'] });
    await open(signal);
    await probe(signal);
    await qualify();
    await click(INSTALL_LABEL);
    await waitForDomTransition(() => message.test(body()) && available('Continue'), signal);
    expect(body()).toMatch(
      /(?:completed|finished).*(?:transaction|installation)|(?:transaction|installation).*(?:completed|finished)/i,
    );
    expect(body()).toMatch(/services may stop after your last server session ends/i);
    expect(link(/user lingering guidance/i)?.hash).toBe('#user-lingering');
    if (changes.capture === 'unknown') {
      expect(body()).toMatch(/installed and verified against this app/i);
      expect(body()).toMatch(/installer report wasn.t confirmed/i);
      expect(body()).not.toMatch(/recorded version cannot be compared/i);
    }
    if (changes.capture !== 'present') {
      expect(body()).toContain('/load ~/.config/imp/capture.tf');
      expect(body()).toMatch(/before.+(?:connect|login)/i);
      expect(body()).not.toMatch(/file (?:is |was )?unchanged|capture (?:is |was )?loaded/i);
      expect(link(/startup file guide/i)?.hash).toBe('#tinyfugue-startup-file');
    }
    expect(requests(CHECK)).toHaveLength(0);
  },
);

it.for(['failed', 'unchecked'] as const)(
  'uses current service and %s health observations instead of historical services',
  async (health, { signal }) => {
    const { responses } = await setup();
    responses[PROBE] = probeReport({
      verdict: 'existing_installation',
      installation: { ...CURRENT, feed: 'inactive', health },
      warnings: ['linger_off'],
      lastAttempt: { ...INSTALLED, currentVerification: 'not_verified' },
    });
    await open(signal);
    await probe(signal, () => available('Continue'));
    expect(body()).toMatch(/previous attempt|last guided attempt/i);
    expect(body()).toMatch(/not verified the current installed files/i);
    expect(body()).toMatch(/feed.{0,30}inactive/i);
    expect(body()).toContain(`relay health ${health}`);
    expect(body()).toMatch(/services aren.t confirmed|not confirmed running|services.+not operational/i);
    expect(body()).toMatch(/lingering is off.+services may stop/i);
    const progress = [...document.querySelectorAll('summary')].find(
      (item) => item.textContent?.trim() === 'Setup progress',
    )!;
    await click(progress);
    const stages = progress.parentElement?.textContent?.replace(/\s+/g, ' ');
    expect(stages).toContain('Matching installed runtime verified — Not verified');
    expect(stages).toContain('User services active and relay healthy — Not confirmed');
    expect(available(INSTALL_LABEL)).toBe(false);
  },
);

it('shows a historical success with no current installation but leaves fresh admission to a new explicit review', async ({
  signal,
}) => {
  const { responses } = await setup();
  responses[PROBE] = probeReport({
    lastAttempt: { ...INSTALLED, currentVerification: 'not_verified', discrepancy: 'installation_absent' },
  });
  await open(signal);
  await probe(signal);
  expect(body()).toMatch(/previous|historical/i);
  expect(body()).toMatch(
    /no (?:current |Imp )?installation|current installation.+(?:absent|not found)|installation.+(?:now absent|no longer present)/i,
  );
  expect(available(INSTALL_LABEL)).toBe(false);
  await qualify();
  expect(requests(INSTALL)).toEqual([]);
});

const FAILED: Partial<AttemptSummary> = {
  currentVerification: 'not_verified',
  transaction: 'not_completed',
  capture: 'not_reached',
  historicalVerification: 'not_reached',
  health: 'not_reached',
  services: 'not_reached',
};

it.for([
  [
    'download failure',
    {
      ...FAILED,
      state: 'failed_no_changes',
      reason: 'download_failed',
      reportQuality: 'not_reached',
      mutation: 'none',
    },
    /before making installation changes/i,
    false,
  ],
  [
    'verified rollback',
    { ...FAILED, state: 'failed_rolled_back', reason: 'installer_failed', rollback: 'complete' },
    /rolled back|restored|reversed its changes/i,
    false,
  ],
  [
    'incomplete rollback',
    { ...FAILED, state: 'unresolved', reason: 'installer_failed', rollback: 'incomplete' },
    /rollback.+(?:incomplete|couldn.t|unconfirmed)|unresolved/i,
    true,
  ],
  [
    'unconfirmed rollback services',
    { ...FAILED, state: 'unresolved', reason: 'installer_failed', rollback: 'services_unconfirmed' },
    /services.+(?:couldn.t|unconfirmed|not confirm)|unresolved/i,
    true,
  ],
  [
    'completed, not verified',
    {
      state: 'installed_unverified',
      reason: 'post_verify_failed',
      currentVerification: 'not_verified',
      historicalVerification: 'no',
    },
    /(?:couldn.t|could not).+verify|unverified/i,
    true,
  ],
] as const satisfies readonly [string, Partial<AttemptSummary>, RegExp, boolean][])(
  'shows recovery appropriate to %s without automatically retrying',
  async ([, changes, message, blocked], { signal }) => {
    const { responses } = await setup();
    const outcome = installAttempt(changes, {
      verdict: blocked ? 'needs_recovery' : 'eligible',
      installation: changes.state === 'installed_unverified' ? CURRENT : report().installation,
    });
    responses[INSTALL] = outcome;
    await open(signal);
    await probe(signal);
    if (outcome.attempt.state === 'unresolved') {
      responses[PROBE] = probeReport({
        verdict: 'needs_recovery',
        lastAttempt: outcome.attempt,
      });
    }
    await qualify();
    await click(INSTALL_LABEL);
    await waitForDomTransition(() => message.test(body()), signal);
    expect(available(INSTALL_LABEL)).toBe(false);
    expect(available('Continue')).toBe(false);
    expect(requests(INSTALL)).toHaveLength(1);
    if (blocked) {
      expect(link(/recover/i)?.href).toMatch(/troubleshoot|deploy|ssh/);
      expect(body()).not.toMatch(/mark (?:this )?(?:attempt|setup) (?:as )?resolved/i);
    } else {
      expect(available('Check again')).toBe(true);
    }
  },
);

it.for([
  ['Stop waiting', installAttempt()],
  ['invalid install response', { result: 'invalid_response' }],
  [
    'refused during admission',
    { result: 'refused', report: report({ verdict: 'needs_recovery', lock: 'held' }) },
  ],
] as const satisfies readonly [string, SetupOutcome][])(
  'uses only a fresh read-only reconciliation probe after %s',
  async ([scenario, outcome], { signal }) => {
    const { responses, onsave } = await setup();
    await open(signal);
    await probe(signal);
    const install = pending<SetupOutcome>({ result: 'stopped' });
    const reconcile = pending<SetupOutcome>({ result: 'stopped' });
    responses[INSTALL] = install.promise;
    responses[PROBE] = reconcile.promise;
    await qualify();
    await click(INSTALL_LABEL);
    const requestId = requests(INSTALL)[0].requestId;
    expect(requests(PROBE)).toHaveLength(1);
    expect(available('Stop waiting')).toBe(true);
    if (scenario === 'Stop waiting') {
      await click('Stop waiting');
      expect(requests(CANCEL)).toEqual([{ requestId }]);
      expect(body()).toMatch(/(?:stopped|stop).+waiting/i);
      expect(body()).toMatch(
        /server.+(?:may|might|could|still).+(?:running|continue|install)|may still be running/i,
      );
      expect(document.activeElement?.getAttribute('role')).toBe('status');
      expect(requests(PROBE)).toHaveLength(1);
    }
    install.resolve(outcome);
    await waitForDomTransition(() => requests(PROBE).length === 2, signal);
    expect(requests(PROBE)[1]).toEqual({
      requestId: expect.any(Number),
      destination: { sshDestination: LOGIN },
    });
    expect(requests(PROBE)[1].requestId).toBeGreaterThan(requestId);
    reconcile.resolve(probeReport({ verdict: 'install_in_progress', lock: 'held' }));
    await waitForDomTransition(() => available('Check again'), signal);
    expect(body()).toMatch(/installation.+(?:running|in progress)|(?:common|installation) lock.+held/i);
    expect(available(INSTALL_LABEL)).toBe(false);
    expect(requests(INSTALL)).toHaveLength(1);
    expect(requests(CHECK)).toEqual([]);
    expect(onsave).not.toHaveBeenCalled();
  },
);

it('does not overlap guided setup with an existing Check or allow Save while a probe is pending', async ({
  signal,
}) => {
  const { responses, onsave } = await setup();
  const check = pending<ManagedCheckResult>('cancelled');
  responses[CHECK] = check.promise;
  await click('Check connection');
  expect(available(ENTRY)).toBe(false);
  expect(available(SAVE)).toBe(false);
  check.resolve('live');
  await waitForDomTransition(() => available(ENTRY), signal);
  await open(signal);
  const read = pending<SetupOutcome>({ result: 'stopped' });
  responses[PROBE] = read.promise;
  await click('Check this server');
  expect(available('Check connection')).toBe(false);
  expect(available(SAVE)).toBe(false);
  expect(available(INSTALL_LABEL)).toBe(false);
  expect(onsave).not.toHaveBeenCalled();
  expect(requests(PROBE)).toHaveLength(1);
});

it.for(['Back and edit', 'profile change', 'Escape', 'title close', 'renderer replacement', 'pagehide'])(
  'cancels a pending probe on %s and rejects its late readiness result',
  async (change, { signal }) => {
    const { responses, settingsStore, onclose, onsave } = await setup();
    const old = pending<SetupOutcome>({ result: 'stopped' });
    responses[PROBE] = old.promise;
    await open(signal);
    await click('Check this server');
    const outgoingId = requests(PROBE)[0].requestId;
    const replacement = { ...SAVED, sshDestination: { ...LOGIN, host: 'different.example.test' } };
    if (change === 'Back and edit') {
      await click('Back');
      await input(field('ssh-host'), replacement.sshDestination.host);
    } else if (change === 'profile change') {
      settingsStore.set({ saved: replacement, running: replacement, pendingRestart: false });
      await settle();
    } else {
      if (change === 'Escape') {
        window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' }));
        expect(onclose).toHaveBeenCalledOnce();
      } else if (change === 'title close') {
        await click(document.querySelector<HTMLButtonElement>('[aria-label="Close connection settings"]')!);
        expect(onclose).toHaveBeenCalledOnce();
      }
      if (change === 'pagehide') {
        window.dispatchEvent(new Event('pagehide'));
        expect(requests(CANCEL)).toEqual([{ requestId: outgoingId }]);
      }
      await unmount(mounted.pop()!);
      await setup({ saved: replacement });
    }
    expect(requests(CANCEL)).toEqual([{ requestId: outgoingId }]);
    expect(available(ENTRY)).toBe(false);
    old.resolve(probeReport());
    await waitForDomTransition(() => available(ENTRY), signal);
    expect(body()).not.toContain('Imp can be set up here');
    expect(onsave).not.toHaveBeenCalled();
    await open(signal);
    expect(available('Check this server')).toBe(true);
    expect(available(INSTALL_LABEL)).toBe(false);
    await click('Check this server');
    expect(requests(PROBE)[1]).toEqual({
      requestId: expect.any(Number),
      destination: { sshDestination: replacement.sshDestination },
    });
    expect(requests(PROBE)[1].requestId).toBeGreaterThan(outgoingId);
    expect(requests(INSTALL)).toEqual([]);
  },
);

it('drops an already-approved draft on a Managed profile change', async ({ signal }) => {
  const { settingsStore, onsave } = await setup();
  await open(signal);
  await probe(signal);
  await qualify();
  const replacement = { ...SAVED, sshDestination: { ...LOGIN, port: 2200 } };
  settingsStore.set({ saved: replacement, running: replacement, pendingRestart: false });
  await settle();
  await open(signal);
  expect(available(INSTALL_LABEL)).toBe(false);
  await probe(signal);
  expect(TF_CONFIRMATIONS.map((label) => control(label, 'checkbox').checked)).toEqual(Array(6).fill(false));
  expect(document.querySelector('input[name="setup-startup-file"]:checked')).toBeNull();
  expect(available(INSTALL_LABEL)).toBe(false);
  expect(requests(PROBE).map((args) => args.destination)).toEqual([
    { sshDestination: LOGIN },
    { sshDestination: replacement.sshDestination },
  ]);
  expect(requests(INSTALL)).toEqual([]);
  expect(onsave).not.toHaveBeenCalled();
});

it('does not continue or reconcile a late success after the installing panel is dismissed', async ({
  signal,
}) => {
  const { responses, onsave } = await setup();
  const install = pending<SetupOutcome>({ result: 'stopped' });
  responses[INSTALL] = install.promise;
  await open(signal);
  await probe(signal);
  await qualify();
  await click(INSTALL_LABEL);
  expect(document.activeElement).toBe(button('Stop waiting'));
  await click('Back');
  expect(requests(CANCEL)).toEqual([{ requestId: requests(INSTALL)[0].requestId }]);
  expect(available(SAVE)).toBe(false);
  install.resolve(installAttempt());
  await waitForDomTransition(() => available(SAVE), signal);
  expect(available('Continue')).toBe(false);
  expect(body()).not.toContain('Capture line added');
  expect(requests(PROBE)).toHaveLength(1);
  expect(requests(CHECK)).toEqual([]);
  expect(onsave).not.toHaveBeenCalled();
});

it('lets keyboard users back out and retains the connection dialog focus loop', async ({ signal }) => {
  await setup();
  await open(signal);
  await probe(signal);
  const titleClose = document.querySelector<HTMLElement>('[aria-label="Close connection settings"]')!;
  titleClose.focus();
  const backward = new KeyboardEvent('keydown', {
    key: 'Tab',
    shiftKey: true,
    bubbles: true,
    cancelable: true,
  });
  titleClose.dispatchEvent(backward);
  expect(backward.defaultPrevented).toBe(true);
  const last = document.activeElement as HTMLElement;
  expect(last).not.toBe(titleClose);
  expect(last.closest('[role="dialog"]')).toBe(titleClose.closest('[role="dialog"]'));
  const forward = new KeyboardEvent('keydown', { key: 'Tab', bubbles: true, cancelable: true });
  last.dispatchEvent(forward);
  expect(forward.defaultPrevented).toBe(true);
  expect(document.activeElement).toBe(titleClose);
  await click('Back');
  expect(document.activeElement).toBe(button(ENTRY));
});
