<script lang="ts">
  import { onMount, tick, untrack } from 'svelte';

  import {
    installManagedServer,
    probeManagedServer,
    serverSetupCapability,
    type SetupCapability,
    type SetupOutcome,
  } from '../lib/serverSetup.ts';
  import {
    cancelManagedConnection,
    GAMEPLAY_RETIREMENT_UNCONFIRMED,
    managedCheckPending,
    managedCheckRestartRequired,
    MANAGED_CHECK_RESTART_MESSAGE,
    managedGameplayRestartRequired,
    ROUTE_ISSUE_MESSAGES,
    type ManagedCheckDestination,
  } from '../lib/tunnel.ts';
  import ServerSetupEvidence from './ServerSetupEvidence.svelte';

  let {
    destination,
    onback,
    oncontinue,
  }: {
    destination: ManagedCheckDestination;
    onback: () => void;
    oncontinue: () => void;
  } = $props();

  const TF_CONFIRMATIONS = [
    'I checked which TinyFugue program my usual launcher actually starts (for example with type -a tf, or the running process’s executable).',
    'That program is TinyFugue 5.2.4 or later.',
    'That build is GMCP-capable.',
    'That build includes the quote-readiness correction. The upstream 5.2.4 release includes it; for a custom or patched build, I confirmed its source includes the change.',
    'My GMCP login works in that TinyFugue today.',
    'I know which startup file that launcher loads.',
  ];
  const MANUAL_GUIDE = 'https://github.com/i-mud/imp/blob/main/deploy/README.md';
  const TF_GUIDE = 'https://github.com/i-mud/imp/blob/main/integrations/tinyfugue/README.md#prerequisites';
  const STOPPED_NOTICE =
    'Imp stopped waiting. The server may still be installing, or the installation may have been interrupted.';
  const encoder = new TextEncoder();

  type Operation = 'probe' | 'install' | 'reconcile';
  type FileChoice = '' | '~/.tfrc' | '~/tfrc' | 'custom';
  let capability = $state<SetupCapability | null>(null);
  let capabilityLoaded = $state(false);
  let outcome = $state.raw<SetupOutcome | null>(null);
  let refusal = $state.raw<SetupOutcome | null>(null);
  let phase = $state<Operation | 'stopping' | null>(null);
  let notice = $state('');
  let confirmations = $state(TF_CONFIRMATIONS.map(() => false));
  let choice = $state<FileChoice>('');
  let customPath = $state('');
  let committedCustomPath = '';
  let refusedPath = $state('');
  let needsRecheck = $state(false);
  let approved = $state(false);
  let knownStartup = $state<{ attemptId: string; path: string } | null>(null);
  let active: { requestId: number; destinationKey: string; stopRequested: boolean } | null = null;
  let closed = false;
  let heading: HTMLHeadingElement;
  let status = $state<HTMLParagraphElement>();
  let resultHeading = $state<HTMLHeadingElement>();
  let stopButton = $state<HTMLButtonElement>();

  const destinationKey = $derived(JSON.stringify(destination));
  let scopedKey: string;
  const destinationLabel = $derived.by(() => {
    if ('sshTarget' in destination) return destination.sshTarget;
    const { host, username, port } = destination.sshDestination;
    return `${username}@${port && host.includes(':') && !host.startsWith('[') ? `[${host}]` : host}${port ? `:${port}` : ''}`;
  });
  const available = $derived(
    !!(capability?.available && capability.version && capability.source && capability.archiveSha256),
  );
  const restartMessage = $derived(
    $managedGameplayRestartRequired
      ? ROUTE_ISSUE_MESSAGES[GAMEPLAY_RETIREMENT_UNCONFIRMED]
      : $managedCheckRestartRequired
        ? MANAGED_CHECK_RESTART_MESSAGE
        : '',
  );
  const blocked = $derived(phase !== null || $managedCheckPending || !!restartMessage);
  const report = $derived(
    outcome?.result === 'server' || outcome?.result === 'attempt' ? outcome.report : null,
  );
  const eligible = $derived(outcome?.result === 'server' && report?.verdict === 'eligible');
  const confirmed = $derived(confirmations.every(Boolean));
  const startupFile = $derived(choice === 'custom' ? customPath : choice);
  const validStartup = $derived(
    (startupFile.startsWith('/') || startupFile.startsWith('~/')) &&
      encoder.encode(startupFile).length <= 1024 &&
      !/[\p{Cc}\p{Cs}]/u.test(startupFile),
  );
  const pathAllowed = $derived(startupFile !== refusedPath);
  const evidencePath = $derived(
    knownStartup && knownStartup.attemptId === report?.lastAttempt?.id ? knownStartup.path : undefined,
  );
  const canContinue = $derived(
    report?.verdict === 'existing_installation' &&
      (!report.lastAttempt ||
        report.lastAttempt.manuallyResolved ||
        !['running', 'unresolved', 'installed_unverified'].includes(report.lastAttempt.state)),
  );

  function cancel(): void {
    if (active && !active.stopRequested) void cancelManagedConnection(active.requestId).catch(() => {});
    active = null;
  }

  onMount(() => {
    void serverSetupCapability()
      .then((result) => {
        if (!closed) capability = result;
      })
      .catch(() => {})
      .finally(() => {
        if (!closed) capabilityLoaded = true;
      });
    heading.focus();
    const close = () => {
      closed = true;
      cancel();
    };
    window.addEventListener('pagehide', close);
    return () => {
      window.removeEventListener('pagehide', close);
      close();
    };
  });

  $effect(() => {
    const key = destinationKey;
    untrack(() => {
      if (scopedKey === key) return;
      cancel();
      scopedKey = key;
      outcome = null;
      refusal = null;
      phase = null;
      notice = '';
      knownStartup = null;
      confirmations = TF_CONFIRMATIONS.map(() => false);
      choice = '';
      customPath = '';
      committedCustomPath = '';
      refusedPath = '';
      needsRecheck = false;
      approved = false;
    });
  });

  function editStartup(nextChoice: FileChoice, nextPath = customPath): void {
    if (nextChoice === choice && nextPath === customPath) return;
    if ((choice && nextChoice !== choice) || committedCustomPath || approved) needsRecheck = true;
    approved = false;
    choice = nextChoice;
    customPath = nextPath;
  }

  async function stopWaiting(): Promise<void> {
    if (phase !== 'install' || active === null) return;
    const requestId = active.requestId;
    active.stopRequested = true;
    phase = 'stopping';
    notice = STOPPED_NOTICE;
    void cancelManagedConnection(requestId).catch(() => {});
    await tick();
    if (!closed && phase === 'stopping') status?.focus();
  }

  async function run(operation: Operation): Promise<void> {
    if (closed || scopedKey !== destinationKey || !available || blocked) return;
    if (
      operation === 'install' &&
      !(eligible && confirmed && validStartup && !needsRecheck && approved && pathAllowed)
    )
      return;

    const key = destinationKey;
    const path = startupFile;
    const previousFocus = document.activeElement;
    approved = false;
    if (operation !== 'reconcile') {
      notice = '';
      refusal = null;
    }
    phase = operation;
    if (operation === 'install') knownStartup = null;

    let result: SetupOutcome;
    try {
      const request =
        operation === 'install' ? installManagedServer(destination, path) : probeManagedServer(destination);
      if (!request) {
        phase = null;
        outcome = null;
        notice =
          'Imp couldn’t start the server check. Wait for any other connection check to finish, then check again.';
        return;
      }
      active = { requestId: request.requestId, destinationKey: key, stopRequested: false };
      if (operation === 'install') {
        void tick().then(() => {
          if (active?.requestId === request.requestId && phase === 'install') stopButton?.focus();
        });
      }
      try {
        result = await request.result;
      } catch {
        result = { result: 'failed', reason: 'connection_failed' };
      }
      if (active?.requestId !== request.requestId || active.destinationKey !== destinationKey) return;
    } catch {
      result = { result: 'failed', reason: 'connection_failed' };
    }
    if (closed || destinationKey !== key) return;
    const stopped = active?.stopRequested ?? false;
    active = null;
    const moveFocus = [previousFocus, stopButton, status, document.body].includes(document.activeElement);
    phase = null;
    if (operation === 'install') {
      if (result.result === 'attempt' && !stopped) {
        knownStartup = { attemptId: result.attempt.id, path };
      }
      if (
        stopped ||
        result.result !== 'attempt' ||
        result.attempt.state === 'unresolved' ||
        ['installer_refused', 'installer_busy'].includes(result.attempt.reason)
      ) {
        const wasStopped = stopped || result.result === 'stopped';
        const wasRefused =
          ['refused', 'invalid_startup_file', 'preseed_missing'].includes(result.result) ||
          (result.result === 'attempt' &&
            ['installer_refused', 'installer_busy'].includes(result.attempt.reason));
        if (!stopped && (result.result === 'invalid_startup_file' || result.result === 'preseed_missing')) {
          refusal = result;
          if (result.result === 'invalid_startup_file') refusedPath = path;
          needsRecheck = true;
        }
        outcome = !stopped && restartMessage ? result : null;
        notice = wasStopped
          ? STOPPED_NOTICE
          : wasRefused
            ? 'The installer refused this request.'
            : 'Imp couldn’t confirm the installation result.';
        if (!restartMessage) {
          if (moveFocus) status?.focus();
          await run('reconcile');
        }
        return;
      }
    }
    outcome = result;
    if (operation !== 'install' && result.result === 'server' && result.report.verdict === 'eligible') {
      if (operation === 'probe') needsRecheck = false;
      if (choice === '~/.tfrc' && result.report.tfrc !== 'present') {
        choice = '';
      }
    }
    await tick();
    if (moveFocus && !closed && phase === null && destinationKey === key && outcome === result)
      resultHeading?.focus();
  }

  function back(): void {
    closed = true;
    cancel();
    onback();
  }
</script>

<section aria-labelledby="server-setup-heading" class="setup-panel">
  <div class="setup-header">
    <h3 id="server-setup-heading" bind:this={heading} tabindex="-1">Set up Imp on this server</h3>
    <button class="manager-btn secondary" type="button" onclick={back}>Back</button>
  </div>
  <p>SSH login: <bdi><code>{destinationLabel}</code></bdi></p>

  {#if !capabilityLoaded}
    <p>Checking whether this build supports guided setup…</p>
  {:else if !available}
    <p>
      This build doesn’t include a server bundle for guided setup. Set up Imp with the manual guide, then
      return to Check connection.
    </p>
    <a href={MANUAL_GUIDE} target="_blank" rel="noopener noreferrer">Manual installation guide</a>
  {:else}
    {#if restartMessage}
      <p class="error" role="alert">{restartMessage}</p>
    {/if}
    {#if phase !== 'install' && phase !== 'stopping' && phase !== 'reconcile'}
      <p>
        Imp will sign in with your SSH login and run a read-only check of this server. It doesn’t change
        anything. Use a server you trust and an SSH login that works without prompts.
      </p>
      <div class="actions">
        <button
          class="manager-btn secondary"
          type="button"
          aria-disabled={blocked || undefined}
          onclick={() => void run('probe')}
        >
          {outcome || notice ? 'Check again' : 'Check this server'}
        </button>
      </div>
    {/if}
    <p class="setup-status" role="status" bind:this={status} tabindex="-1">
      {#if phase === 'install'}Installing on the server. This can take a few minutes. Keep Imp open.
      {:else if phase === 'probe'}Checking this server…
      {:else if notice}{notice}{phase === 'stopping'
          ? ' Imp will check what the server recorded.'
          : phase === 'reconcile'
            ? ' Imp is checking what the server recorded.'
            : ''}{/if}
    </p>
    {#if phase === 'install'}
      <div class="actions">
        <button
          class="manager-btn secondary"
          type="button"
          bind:this={stopButton}
          onclick={() => void stopWaiting()}>Stop waiting</button
        >
      </div>
    {:else if phase === null}
      {#if outcome || refusal}
        <h4 bind:this={resultHeading} tabindex="-1">What Imp found</h4>
        {#if refusal}<ServerSetupEvidence outcome={refusal} />{/if}
        {#if outcome}<ServerSetupEvidence
            {outcome}
            {...evidencePath === undefined ? {} : { startupFile: evidencePath }}
          />{/if}
      {/if}
      {#if canContinue}
        <div class="actions">
          <button
            class="manager-btn primary"
            type="button"
            disabled={blocked}
            onclick={() => {
              if (!blocked) oncontinue();
            }}>Continue</button
          >
        </div>
      {:else if eligible && !restartMessage}
        <p>This check doesn’t authorize changes. Imp checks the server again before installing.</p>
        <details open>
          <summary>TinyFugue prerequisites</summary>
          <p>
            Imp can’t check these for you. A version number alone doesn’t prove a custom build has the
            correction.
          </p>
          <div class="confirmations" role="group" aria-label="TinyFugue prerequisites">
            {#each TF_CONFIRMATIONS as confirmation, index (confirmation)}
              <div>
                <label class="choice">
                  <input
                    type="checkbox"
                    bind:checked={confirmations[index]}
                    onchange={() => {
                      approved = false;
                    }}
                  />
                  <span id={`setup-tf-confirmation-${index}`}>{confirmation}</span>
                </label>
                <a
                  href={TF_GUIDE}
                  target="_blank"
                  rel="noopener noreferrer"
                  aria-describedby={`setup-tf-confirmation-${index}`}>How to check</a
                >
              </div>
            {/each}
          </div>
          {#if !confirmed}
            <p>
              Can’t confirm all six? Review the <a
                href={MANUAL_GUIDE}
                target="_blank"
                rel="noopener noreferrer">manual installation guide</a
              > before continuing.
            </p>
          {/if}
        </details>
        {#if confirmed}
          <fieldset>
            <legend>Startup file</legend>
            <p>
              Choose the file your TinyFugue launcher actually loads. With <code>-fFILE</code>, use that file.
              Otherwise TinyFugue tries <code>~/.tfrc</code>, then <code>~/tfrc</code>.
            </p>
            {#each report?.tfrc === 'present' ? ['~/.tfrc', '~/tfrc', 'custom'] : ['~/tfrc', 'custom'] as option (option)}
              <label class="choice">
                <input
                  type="radio"
                  name="setup-startup-file"
                  checked={choice === option}
                  onchange={() => editStartup(option as FileChoice)}
                />
                <span>{option === 'custom' ? 'Another file' : option}</span>
              </label>
            {/each}
            {#if choice === 'custom'}
              <label class="path-field">
                Startup file path
                <textarea
                  rows="1"
                  autocomplete="off"
                  autocapitalize="none"
                  spellcheck="false"
                  value={customPath}
                  aria-invalid={(customPath !== '' && !validStartup) || undefined}
                  aria-describedby="setup-startup-help"
                  oninput={(event) => editStartup('custom', event.currentTarget.value)}
                  onchange={() => {
                    if (validStartup) committedCustomPath = customPath;
                  }}
                ></textarea>
              </label>
              <p id="setup-startup-help" class:error={customPath !== '' && !validStartup}>
                Use an absolute path or a path starting with <code>~/</code>, up to 1024 UTF-8 bytes and with
                no control characters.
              </p>
            {/if}
          </fieldset>
          {#if needsRecheck}
            {#if validStartup && !pathAllowed}
              <p>Choose a different startup file before checking again.</p>
            {:else}
              <p>
                Check the server again before approving this startup file. <button
                  class="manager-btn secondary"
                  type="button"
                  disabled={blocked || !validStartup}
                  onclick={() => void run('probe')}>Check this server again</button
                >
              </p>
            {/if}
          {/if}
          {#if validStartup}
            <details open>
              <summary>Review and approve</summary>
              <p>
                <strong>On <bdi><code>{destinationLabel}</code></bdi>, for this login only:</strong> install
                Imp server {capability?.version}.
              </p>
              {#if capability?.source === 'preseeded'}
                <p>
                  Test build: uses <code
                    >~/.imp-provision/incoming/imp-server-{capability.version}-linux-x86_64.tar.gz</code
                  > on this server. It doesn’t download the bundle.
                </p>
              {:else}
                <p>
                  Downloads <code>imp-server-{capability?.version}-linux-x86_64.tar.gz</code> and its checksum from
                  Imp’s GitHub release for this build.
                </p>
              {/if}
              <p>
                Imp checks the bundle against the SHA-256 fingerprint built into this exact app build. It
                isn’t an independent publisher signature.
              </p>
              <p>
                Writes to <code>~/.local/share/imp</code>, <code>~/.config/imp</code>,
                <code>~/.local/state/imp</code>, <code>~/.local/bin</code> and
                <code>~/.config/systemd/user</code>. Enables and starts the <code>imp-relay</code> and
                <code>imp-feed</code>
                user services. Keeps setup records in <code>~/.imp-provision</code>.
              </p>
              <p>
                <strong>Startup file <bdi><code class="exact-path">{startupFile}</code></bdi>:</strong> adds
                <code>/load ~/.config/imp/capture.tf</code> at the top and keeps a backup. If Imp can’t confirm
                the line belongs there, it leaves adding the line to you and still installs the server. If this
                path is a link, choose the actual file instead.
              </p>
              <p>
                No sudo or system packages. Imp doesn’t change TinyFugue itself, SSH settings, Direct
                connections, or whether services stay active after logout (lingering).
              </p>
              <p>
                Keep Imp open until setup finishes. If you stop waiting, close setup, or lose the connection,
                the server may keep installing or the installation may be interrupted.
              </p>
              <label class="choice approval">
                <input
                  type="checkbox"
                  bind:checked={approved}
                  disabled={needsRecheck || blocked || !pathAllowed}
                />
                <span
                  >I approve these changes on <bdi><code>{destinationLabel}</code></bdi>, including the
                  selected startup file <bdi><code class="exact-path">{startupFile}</code></bdi>. I trust this
                  server and am using the account that runs TinyFugue.</span
                >
              </label>
              <div class="actions">
                <button
                  class="manager-btn primary"
                  type="button"
                  disabled={blocked || needsRecheck || !approved || !pathAllowed}
                  onclick={() => void run('install')}>Install on server</button
                >
              </div>
            </details>
          {/if}
        {/if}
      {/if}
    {/if}
  {/if}
</section>

<style>
  .setup-panel {
    display: grid;
    align-content: start;
    gap: var(--space-4);
    max-height: 30rem;
    overflow-y: auto;
    overscroll-behavior: contain;
    scrollbar-width: thin;
    scrollbar-color: var(--muted) transparent;
    padding-inline: var(--space-1);
    font-size: var(--font-sm);
    line-height: 1.4;
    overflow-wrap: anywhere;
  }

  h3,
  h4,
  p {
    margin: 0;
  }

  h3 {
    font-size: var(--font-md);
  }

  p {
    color: var(--muted);
  }

  a {
    color: var(--text);
    text-underline-offset: 0.13em;
  }

  .setup-header,
  .actions {
    display: flex;
    align-items: start;
    gap: var(--space-4);
  }

  .setup-header {
    justify-content: space-between;
  }

  .setup-status:empty:not(:focus) {
    display: none;
  }

  details,
  fieldset {
    border: 0;
    border-top: 1px solid var(--divider);
    min-width: 0;
    margin: 0;
    padding: var(--space-4) 0 0;
  }

  summary,
  legend {
    font-weight: 600;
  }

  summary {
    width: fit-content;
    cursor: pointer;
  }

  details > :not(summary) {
    margin-top: var(--space-4);
  }

  .confirmations {
    display: grid;
    gap: var(--space-4);
  }

  .choice {
    display: grid;
    grid-template-columns: auto minmax(0, 1fr);
    align-items: start;
    gap: var(--space-4);
    min-height: var(--manager-button-height);
    padding-block: var(--space-2);
    cursor: pointer;
  }

  .choice input {
    margin: 0.1em 0 0;
    accent-color: var(--accent);
  }

  .confirmations a {
    margin-inline-start: calc(13px + var(--space-4));
    font-size: var(--font-xs);
  }

  .path-field {
    display: grid;
    gap: var(--space-2);
    margin-block: var(--space-2);
  }

  .path-field textarea {
    width: 100%;
    min-width: 0;
    padding: var(--space-3) var(--space-4);
    border: 1px solid var(--input-border);
    border-radius: var(--radius);
    background: var(--input-bg);
    color: var(--text);
    font: inherit;
    user-select: text;
    resize: none;
  }

  .exact-path {
    white-space: pre-wrap;
  }

  .error {
    color: var(--bad-text);
  }

  :is(input, textarea, a, summary):focus-visible {
    outline: 2px solid var(--accent-focus);
    outline-offset: 1px;
  }

  button:disabled,
  button[aria-disabled='true'] {
    opacity: var(--opacity-disabled);
    cursor: default;
  }
</style>
