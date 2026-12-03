<script lang="ts">
  import type { SetupOutcome, StartupRefusal } from '../lib/serverSetup.ts';
  import {
    GAMEPLAY_RETIREMENT_UNCONFIRMED,
    MANAGED_CHECK_RESTART_MESSAGE,
    ROUTE_ISSUE_MESSAGES,
  } from '../lib/tunnel.ts';

  let { outcome, startupFile }: { outcome: SetupOutcome; startupFile?: string } = $props();

  const DEPLOY_GUIDE = 'https://github.com/i-mud/imp/blob/main/deploy/README.md';
  const TF_GUIDE = 'https://github.com/i-mud/imp/blob/main/integrations/tinyfugue/README.md';
  const FAILURES: Record<Extract<SetupOutcome, { result: 'failed' }>['reason'], string> = {
    invalid_destination: 'Check the server login or SSH alias and try again.',
    ssh_unavailable: 'OpenSSH is unavailable. Install or enable the OpenSSH client, then try again.',
    host_verification: 'SSH could not verify the server. Verify its host key in OpenSSH before retrying.',
    authentication: 'SSH sign-in failed. Set up a key or SSH agent for sign-in without prompts.',
    connection_failed: 'SSH could not reach the server. Check your server address, port and network.',
    timeout: 'The SSH setup request timed out. Check the server again before trying an installation.',
    cancelled: 'The SSH setup request stopped. Check the server before trying an installation again.',
    forwarding_unavailable:
      'SSH could not reach the remote Imp port. Check that the relay is running and SSH allows forwarding.',
    invalid_protocol: 'The remote Imp relay did not return a supported state feed.',
    live: 'The relay reported live state, but that does not verify server setup.',
    stale: 'The relay reported stale state, but that does not verify server setup.',
    down: 'The relay reported its feed is down. Check that TinyFugue is running capture.',
    no_usable_state: 'The relay did not return usable game state.',
    busy: 'Another SSH operation is running. Try again after it finishes.',
    retirement_unconfirmed: MANAGED_CHECK_RESTART_MESSAGE,
    gameplay_retirement_unconfirmed: ROUTE_ISSUE_MESSAGES[GAMEPLAY_RETIREMENT_UNCONFIRMED],
  };
  const STARTUP_REFUSALS: Record<StartupRefusal, string> = {
    symlink: 'The startup path contains a symbolic link. Choose the real file it points to.',
    missing: 'The selected startup file could not be found. Check which file your launcher loads.',
    not_regular: 'The startup path is not a regular file. Choose the file your launcher loads.',
    not_owned: 'This SSH login does not own the startup file. Check the login and file ownership.',
    not_writable:
      'This SSH login cannot safely write to the startup file. Ask your server administrator to review its permissions and access rules.',
    invalid_path:
      'Use the actual startup file’s absolute or ~/ path (up to 1,024 bytes, no control characters). Protected files, hard links and unsafe parent directories aren’t accepted.',
  };
  const ATTEMPT_STATUS: Record<string, string> = {
    installed: 'The installation finished.',
    installed_unverified: 'The installation finished, but Imp couldn’t verify it matches this app.',
    failed_no_changes: 'Installation stopped before making installation changes.',
    failed_rolled_back: 'Installation failed. The installer verified that it reversed its changes.',
    unresolved: 'Imp could not confirm how the installation ended or whether changes remain.',
  };
  const REASONS: Record<string, string> = {
    launch_failed: 'The server could not start the installer.',
    download_failed: 'The server could not download the Imp bundle. Check its access to GitHub.',
    preseed_missing: 'This test build needs its matching bundle in ~/.imp-provision/incoming.',
    digest_mismatch: 'The bundle did not match the fingerprint built into this app. Do not use that bundle.',
    sidecar_mismatch: 'The downloaded checksum file did not match the expected bundle.',
    extract_failed: 'The server could not unpack the bundle. Check available disk space.',
    installer_refused: 'The installer refused to change the server. Check it again before retrying.',
    installer_busy: 'Another installation holds the lock. Check the server again after it finishes.',
    installer_failed: 'The server installer reported an error.',
    installer_timeout: 'The server installer timed out.',
    post_verify_failed: 'The server did not pass the installed runtime check.',
  };
  const PHASE: Record<string, string> = {
    download: 'Getting the bundle',
    verify: 'Checking the bundle fingerprint',
    extract: 'Unpacking the bundle',
    install: 'Running the installer',
    post_verify: 'Checking the installed runtime',
  };
  const BINDING: Record<string, string> = {
    matches_candidate: 'Recorded version and bundle fingerprint match this app',
    different_version: 'Recorded version differs from this app',
    different_digest: 'Recorded bundle fingerprint differs from this app',
    unknown: 'Could not compare the recorded bundle with this app',
  };
  const DISCREPANCY: Record<string, string> = {
    installation_absent: 'The previous attempt completed, but this check found no Imp installation.',
    installation_unknown:
      'The previous attempt completed, but this check could not determine the current installation or its version.',
    version_mismatch:
      'The currently installed version differs from the version recorded by the previous attempt.',
    unknown:
      'The previous attempt completed, but its recorded version cannot be compared with the current installation.',
  };

  const report = $derived('report' in outcome ? outcome.report : null);
  const isInstall = $derived(outcome.result === 'attempt');
  const attempt = $derived(outcome.result === 'attempt' ? outcome.attempt : report?.lastAttempt);
  const installation = $derived(report?.installation);
  const tools = $derived(report?.missing.filter((item) => item !== 'user_manager') ?? []);
  const recovery = $derived(
    report?.verdict === 'needs_recovery' ||
      report?.verdict === 'unsafe_paths' ||
      report?.verdict === 'indeterminate' ||
      (!attempt?.manuallyResolved &&
        (attempt?.state === 'unresolved' || attempt?.state === 'installed_unverified')),
  );
  const verified = $derived(isInstall && attempt?.currentVerification === 'verified');
  const services = $derived(
    installation?.relay === 'active' && installation.feed === 'active' && installation.health === 'ok',
  );
  const startup = $derived(startupFile ?? 'the startup file used for that attempt');
  const captureRecorded = $derived(attempt?.capture === 'inserted' || attempt?.capture === 'present');

  const stages = $derived([
    ['SSH sign-in and server command', 'Confirmed'],
    [
      'Fresh installation admitted',
      isInstall ? 'Confirmed' : attempt ? 'Recorded in attempt history' : 'Not run',
    ],
    [
      'Installation transaction completed',
      attempt?.transaction === 'completed'
        ? isInstall
          ? 'Confirmed'
          : 'Recorded in attempt history'
        : attempt?.transaction === 'not_completed'
          ? 'Did not complete'
          : 'Not confirmed',
    ],
    ['Matching installed runtime verified', verified ? 'Confirmed' : 'Not verified'],
    [
      'TinyFugue capture line',
      attempt?.capture === 'review_required'
        ? 'Needs your review'
        : captureRecorded
          ? verified
            ? 'Confirmed in installer report'
            : 'Recorded, not checked now'
          : 'Not confirmed',
    ],
    ['User services active and relay healthy', services ? 'Observed on server' : 'Not confirmed'],
    ['Check connection from this PC', 'Not checked here'],
    ['Save and connect', 'Not applied by setup'],
    ['Intended character’s live vitals', 'Your confirmation needed'],
  ]);

  function label(value: string): string {
    return value.replaceAll('_', ' ');
  }
</script>

{#if report && installation}
  <div class="evidence">
    <div class="verdict" role="status">
      {#if outcome.result === 'refused'}<p>Guided installation was refused.</p>{/if}
      {#if isInstall && attempt}
        <p><strong>{ATTEMPT_STATUS[attempt.state]}</strong></p>
        {#if verified}<p>Imp {installation.version} was installed and verified against this app.</p>{/if}
        {#if REASONS[attempt.reason]}<p>{REASONS[attempt.reason]}</p>{/if}
      {:else if report.verdict === 'eligible'}
        <p><strong>Imp can be set up here.</strong></p>
      {:else if report.verdict === 'existing_installation'}
        {#if installation.version === report.expectedVersion}
          <p><strong>Imp {installation.version} is installed.</strong></p>
        {:else if installation.version === 'invalid' || installation.version === 'none'}
          <p>
            <strong>Imp is installed, but this check couldn’t read its version.</strong> Use the manual guide to
            review it.
          </p>
        {:else}
          <p>
            <strong>Imp {installation.version} is installed; this app is {report.expectedVersion}.</strong>
            Imp doesn’t upgrade or downgrade servers. You can still check the connection, or update the server with
            the manual guide.
          </p>
        {/if}
      {:else if report.verdict === 'install_in_progress'}
        <p>
          <strong>An Imp installation is running on this server.</strong> The shared lock doesn’t identify which
          installer holds it.
        </p>
        {#if attempt?.phase}<p>Phase of the last recorded guided attempt: {PHASE[attempt.phase]}.</p>{/if}
      {:else if report.verdict === 'needs_recovery' || report.verdict === 'indeterminate' || report.verdict === 'unsafe_paths'}
        <p>
          <strong
            >A previous installation or server path needs attention before Imp can set up this server.</strong
          >
        </p>
        {#if report.verdict === 'unsafe_paths'}
          <p>
            Ask your server administrator to check ownership, permissions, ACLs and symbolic links. Guided
            setup will not change them.
          </p>
        {:else if report.verdict === 'indeterminate'}
          <p>
            The check could not determine the current installation state safely. Ask your server administrator
            to review the user’s systemd configuration, file permissions and ACLs before using guided setup.
          </p>
        {/if}
      {:else if report.verdict === 'missing_prerequisites'}
        <p><strong>This login is missing server prerequisites.</strong></p>
        {#if tools.length}<p>Missing tools: {tools.join(', ')}.</p>{/if}
        {#if report.missing.includes('user_manager')}<p>
            User services (systemd) aren’t available to this login.
          </p>{/if}
        <p>Ask your server administrator.</p>
      {:else if report.verdict === 'unsupported_platform'}
        <p>
          <strong>Guided setup supports Debian 12 or newer and Ubuntu 24.04 or newer on x86_64.</strong>
          Use the manual installation guide for this server.
        </p>
      {:else if report.verdict === 'unsupported_account'}
        <p><strong>Sign in as the account that runs TinyFugue, not root.</strong></p>
      {/if}
    </div>

    {#if report.verdict === 'unsupported_platform' || (report.verdict === 'existing_installation' && installation.version !== report.expectedVersion)}
      <p><a href={DEPLOY_GUIDE} target="_blank" rel="noopener noreferrer">Manual installation guide</a></p>
    {/if}
    {#if installation.direct === 'yes'}
      <p>
        This server has retained Direct connection settings. Imp won’t change them. This check doesn’t tell
        you if a Direct endpoint is active or reachable.
      </p>
    {/if}
    {#if installation.state === 'present'}
      <p>
        Server reported: relay {installation.relay}; feed {installation.feed}; relay health {installation.health}.
      </p>
      {#if !services}
        <p>
          Imp is installed, but its services aren’t confirmed running. See how to
          <a href={`${DEPLOY_GUIDE}#verifying-the-deployment`} target="_blank" rel="noopener noreferrer"
            >check the user services</a
          >.
        </p>
      {/if}
    {/if}
    {#if report.verdict === 'eligible' && report.warnings.includes('low_disk')}
      <p>
        Space on the home filesystem looks low for this bundle. This is an estimate, not a setup requirement.
      </p>
    {/if}
    {#if (installation.state === 'present' || attempt?.transaction === 'completed') && (report.warnings.includes('linger_off') || report.warnings.includes('linger_unknown'))}
      <p>
        {report.warnings.includes('linger_off')
          ? 'Lingering is off.'
          : 'Imp couldn’t check whether lingering is enabled.'}
        User services may stop after your last server session ends. Imp doesn’t enable lingering. See the
        <a href={`${DEPLOY_GUIDE}#user-lingering`} target="_blank" rel="noopener noreferrer"
          >user lingering guidance</a
        >.
      </p>
    {/if}

    {#if attempt}
      {#if !isInstall}
        <div class="history">
          <p><strong>Last guided attempt:</strong> {ATTEMPT_STATUS[attempt.state]}</p>
          {#if REASONS[attempt.reason]}<p>{REASONS[attempt.reason]}</p>{/if}
          {#if attempt.historicalVerification === 'yes'}
            <p>
              The recorded attempt verified its installation at the time. This read-only check has not
              verified the current installed files.
            </p>
          {/if}
          {#if attempt.historyBinding === 'different_version' || attempt.historyBinding === 'different_digest'}
            <p>{BINDING[attempt.historyBinding]}. That does not identify the files installed now.</p>
          {/if}
        </div>
      {/if}
      {#if attempt.manuallyResolved}
        <p>
          The last attempt was marked resolved manually on the server. That does not verify the installation.
        </p>
      {/if}
      {#if !verified && DISCREPANCY[attempt.discrepancy]}
        <p>{DISCREPANCY[attempt.discrepancy]}</p>
      {/if}
      {#if attempt.transaction === 'completed'}
        {#if attempt.reportQuality === 'missing' || attempt.reportQuality === 'invalid'}
          <p>
            The transaction completed, but the installer report wasn’t confirmed. That alone doesn’t tell you
            what happened to the startup file.
          </p>
        {/if}
        {#if attempt.capture === 'inserted'}
          <p>
            {isInstall ? 'Capture line added' : 'The recorded attempt added the capture line'} at the top of {startup};
            backup kept.
          </p>
        {:else if attempt.capture === 'present'}
          <p>
            Capture line already in {startup} when the {isInstall ? 'installer ran' : 'attempt was recorded'};
            Imp didn’t add another.
          </p>
        {:else if attempt.capture === 'review_required' || attempt.capture === 'unknown'}
          <p>
            {attempt.capture === 'review_required'
              ? 'Imp didn’t add the capture line to'
              : 'Imp couldn’t confirm what happened to'}
            {startup}.
            {#if installation.state === 'present'}
              Review the file your launcher actually loads. Check that it loads <code
                >/load ~/.config/imp/capture.tf</code
              >
              once, before your connect or login commands.
            {/if}
            See the
            <a href={`${DEPLOY_GUIDE}#tinyfugue-startup-file`} target="_blank" rel="noopener noreferrer"
              >startup file guide</a
            >.
          </p>
        {/if}
      {/if}
      {#if attempt.rollback === 'incomplete'}
        <p>Rollback was incomplete. Keep the setup records and backups for review.</p>
      {:else if attempt.rollback === 'services_unconfirmed'}
        <p>
          The installer could not confirm that service changes were reversed. Keep the setup records and
          backups for review.
        </p>
      {/if}
    {/if}

    {#if recovery}
      <p>
        <a href={`${DEPLOY_GUIDE}#guided-setup-recovery`} target="_blank" rel="noopener noreferrer"
          >Guided setup recovery guide</a
        >. Review the server before retrying. Any required attempt resolution must be done manually on the
        server.
      </p>
    {:else if report.verdict === 'existing_installation'}
      <p>
        Choose Continue to check the connection, then choose Save and connect. Start TinyFugue fresh with your
        startup file (or <a
          href={`${TF_GUIDE}#running-normal-production-path`}
          target="_blank"
          rel="noopener noreferrer">load capture safely in a running session</a
        >). Check that capture loads before your login commands; Imp can’t verify that order. Log in and watch
        for your intended character’s vitals to change. “Waiting for game data” isn’t success yet.
      </p>
    {/if}

    <details>
      <summary>Setup progress</summary>
      <ol>
        {#each stages as [stage, status] (stage)}
          <li>{stage} <span>— {status}</span></li>
        {/each}
      </ol>
      <p>A server check does not test the relay from this PC. Use Check connection for that.</p>
      <p>
        The capture result does not verify that TinyFugue loads it before login. Live vitals confirm capture
        works, not its load order.
      </p>
    </details>
    <details>
      <summary>Server details</summary>
      <dl>
        <dt>App’s server version</dt>
        <dd>{report.expectedVersion}</dd>
        <dt>Observed installation</dt>
        <dd>{installation.state}{installation.state === 'present' ? ` (${installation.version})` : ''}</dd>
        <dt>Installation lock</dt>
        <dd>{report.lock}</dd>
        <dt><code>~/.tfrc</code></dt>
        <dd>{report.tfrc} (not selected automatically)</dd>
        {#if installation.state !== 'present'}
          <dt>Relay / feed / health</dt>
          <dd>{installation.relay} / {installation.feed} / {installation.health}</dd>
        {/if}
        {#if installation.direct !== 'yes'}
          <dt>Retained Direct settings</dt>
          <dd>{installation.direct}</dd>
        {/if}
      </dl>
    </details>
    {#if attempt}
      <details>
        <summary>{isInstall ? 'Installation record' : 'Last guided attempt details'}</summary>
        <dl>
          <dt>Attempt</dt>
          <dd><code>{attempt.id}</code></dd>
          {#if attempt.phase}<dt>Last phase</dt>
            <dd>{PHASE[attempt.phase]}</dd>{/if}
          <dt>Transaction</dt>
          <dd>{label(attempt.transaction)}</dd>
          <dt>Installer report</dt>
          <dd>{label(attempt.reportQuality)}</dd>
          <dt>Changes</dt>
          <dd>{label(attempt.mutation)}</dd>
          <dt>Rollback</dt>
          <dd>{label(attempt.rollback)}</dd>
          <dt>Capture line</dt>
          <dd>{label(attempt.capture)}</dd>
          <dt>Runtime verified at the time</dt>
          <dd>{label(attempt.historicalVerification)}</dd>
          <dt>Services / relay health then</dt>
          <dd>{label(attempt.services)} / {label(attempt.health)}</dd>
          <dt>Manually resolved</dt>
          <dd>{attempt.manuallyResolved === null ? 'Unknown' : attempt.manuallyResolved ? 'Yes' : 'No'}</dd>
          <dt>Recorded bundle</dt>
          <dd>{BINDING[attempt.historyBinding]}</dd>
          <dt>Current verification</dt>
          <dd>{verified ? 'Verified by this installation' : 'Not verified'}</dd>
        </dl>
      </details>
    {/if}
  </div>
{:else if outcome.result !== 'stopped'}
  <div class="evidence" role="status">
    {#if outcome.result === 'failed'}
      <p>{FAILURES[outcome.reason]}</p>
    {:else if outcome.result === 'command_unavailable'}
      <p>
        This SSH login couldn’t run the server check command. Use the Linux login that runs TinyFugue, or ask
        your server administrator.
      </p>
    {:else if outcome.result === 'invalid_response'}
      <p>
        Imp didn’t get a complete, valid setup response. Check the server again before trying an installation.
      </p>
    {:else if outcome.result === 'invalid_startup_file'}
      <p>{STARTUP_REFUSALS[outcome.reason]} The installation did not start.</p>
    {:else if outcome.result === 'preseed_missing'}
      <p>{REASONS.preseed_missing} The installation did not start.</p>
    {:else if outcome.result === 'unavailable'}
      <p>
        This build doesn’t include a paired server bundle for guided setup. Use the
        <a href={DEPLOY_GUIDE} target="_blank" rel="noopener noreferrer">manual installation guide</a>.
      </p>
    {/if}
  </div>
{/if}

<style>
  .evidence {
    display: grid;
    min-width: 0;
    gap: var(--space-4);
    color: var(--muted);
    font-size: var(--font-xs);
    line-height: 1.45;
    overflow-wrap: anywhere;
  }

  .verdict,
  .history {
    display: grid;
    gap: var(--space-2);
  }

  p,
  dd {
    margin: 0;
  }

  strong,
  a,
  summary,
  li,
  dd {
    color: var(--text);
  }

  a {
    text-underline-offset: 0.14em;
  }

  details {
    border-top: 1px solid var(--divider);
  }

  summary {
    padding-block: var(--space-3);
    cursor: pointer;
  }

  ol,
  dl {
    margin: 0 0 var(--space-3);
  }

  ol {
    padding-inline-start: 1.5em;
  }

  li + li {
    margin-top: var(--space-2);
  }

  li span {
    color: var(--muted);
  }

  dl {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(0, 3fr);
    gap: var(--space-2) var(--space-4);
  }
</style>
