import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { createHash } from 'node:crypto';
import { appendFileSync, existsSync, readFileSync, writeFileSync } from 'node:fs';
import { createServer } from 'node:net';
import { join } from 'node:path';
import { setTimeout as delay } from 'node:timers/promises';
import { isDeepStrictEqual } from 'node:util';

import { createClickTracker } from './installed-click-evidence.mjs';
import { setupManagedCheckBrowser } from './managed-check-browser-fixture.mjs';
import {
  matchingServer,
  serverReport,
  setupAttempt,
  setupServerSetupBrowser,
} from './server-setup-browser-fixture.mjs';

// PowerShell verifies installed WebView ownership; the browser mode needs a dedicated headless profile.
const endpoint = `http://127.0.0.1:${Number(process.argv[2])}`;
const [phase, tunnelConfig, fixturePort, screenshotArgument, diagnosticFixture, desktopPid] =
  process.argv.slice(3);
const screenshotDirectory = screenshotArgument === '-' ? undefined : screenshotArgument;
const browser = phase.startsWith('browser-');
const diagnoseInstalled =
  !browser && process.env.GITHUB_ACTIONS === 'true' && process.env.IMP_ACCEPTANCE_RUNNER === 'github-hosted';
const clicks = createClickTracker();
if (browser && !/^[a-f0-9]{24}$/.test(tunnelConfig ?? '')) {
  throw new Error('Browser acceptance requires its disposable page nonce');
}
const pageUrl = browser
  ? `http://localhost:1420/?managed-check-fixture=${tunnelConfig}`
  : 'http://tauri.localhost/';
setTimeout(() => {
  console.error('Connection UI acceptance timed out');
  process.exit(1);
}, 150_000).unref();

async function waitFor(probe, description) {
  const deadline = Date.now() + 12_000;
  do {
    const result = await probe();
    if (result) return result;
    await delay(100);
  } while (Date.now() < deadline);
  throw new Error(`Timed out waiting for ${description}`);
}

const debuggerUrl = await waitFor(
  async () => {
    try {
      const response = await fetch(`${endpoint}/json/list`, { signal: AbortSignal.timeout(1000) });
      const pages = await response.json();
      return pages.find((page) => page.type === 'page' && page.url === pageUrl)?.webSocketDebuggerUrl;
    } catch {
      return null; // The browser listener can come up before its page is registered.
    }
  },
  browser ? 'the disposable Chromium fixture page' : 'the installed Imp page',
);
assert.equal(new URL(debuggerUrl).host, new URL(endpoint).host);
const socket = new WebSocket(debuggerUrl);
await new Promise((resolve, reject) => {
  socket.addEventListener('open', resolve, { once: true });
  socket.addEventListener('error', reject, { once: true });
});

// WebView socket traffic of this page and of every page that replaces it. Frames can carry
// credentials, so they are only ever compared, never printed.
const network = { created: [], opened: new Set(), closed: new Set() };
socket.addEventListener('message', ({ data }) => {
  const { method, params } = JSON.parse(data);
  if (method === 'Network.webSocketCreated') network.created.push({ id: params.requestId, url: params.url });
  else if (
    method === 'Network.webSocketFrameReceived' ||
    (method === 'Network.webSocketHandshakeResponseReceived' && params.response?.status === 101)
  ) {
    network.opened.add(params.requestId);
  } else if (method === 'Network.webSocketClosed') network.closed.add(params.requestId);
});
const socketsTo = (url, from = 0) => network.created.slice(from).filter((created) => created.url === url);
const onlySocketsTo = (prefix, from) =>
  network.created.slice(from).every(({ url }) => url.startsWith(prefix));
// Connected consumers only: attempts made before an endpoint listened have already closed.
const liveSocketsTo = (url) =>
  waitFor(() => {
    const live = socketsTo(url)
      .map(({ id }) => id)
      .filter((id) => network.opened.has(id) && !network.closed.has(id));
    return live.length > 0 && live;
  }, `a connected consumer of ${url}`);

let sequence = 0;
function cdp(method, params) {
  const id = ++sequence;
  return new Promise((resolve, reject) => {
    function receive({ data }) {
      const response = JSON.parse(data);
      if (response.id !== id) return;
      socket.removeEventListener('message', receive);
      if (response.error) reject(new Error(`${method} failed: ${response.error.message}`));
      else resolve(response.result);
    }
    socket.addEventListener('message', receive);
    socket.send(JSON.stringify({ id, method, params }));
  });
}

async function evaluate(expression) {
  const { result, exceptionDetails } = await cdp('Runtime.evaluate', {
    expression,
    returnByValue: true,
    awaitPromise: true,
  });
  ok(exceptionDetails === undefined, 'Reading the test page failed');
  return result.value;
}

let browserWidth;
async function syncBrowserViewport() {
  if (!browser) return;
  const width = (await evaluate('window.managedCheckFixture?.size?.Logical.width')) ?? 320;
  if (width === browserWidth) return;
  await cdp('Emulation.setDeviceMetricsOverride', {
    width,
    height: 850,
    deviceScaleFactor: 1,
    mobile: false,
  });
  browserWidth = width;
}

function visibleText(text) {
  return waitFor(() => evaluate(`document.body?.innerText.includes(${JSON.stringify(text)})`), text);
}

async function click(selector, text) {
  await syncBrowserViewport();
  const interaction = clicks.begin();
  const point = await waitFor(
    () =>
      evaluate(`(async () => {
      const element = [...document.querySelectorAll(${JSON.stringify(selector)})].find((candidate) =>
        candidate.getClientRects().length && !candidate.disabled &&
        (${JSON.stringify(text ?? null)} === null || candidate.textContent.trim() === ${JSON.stringify(text ?? null)}));
      if (!element) return null;
      element.scrollIntoView({block: 'nearest'});
      // Route and validation changes resize the native window after the DOM changes.
      const before = element.getBoundingClientRect();
      await new Promise(resolve => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      const {x, y, width, height} = element.getBoundingClientRect();
      if (x !== before.x || y !== before.y || width !== before.width || height !== before.height) return null;
      const center = {x: x + width / 2, y: y + height / 2};
      if (!element.contains(document.elementFromPoint(center.x, center.y))) return null;
      if (${J(diagnoseInstalled)}) {
        // Each interaction owns one observer; a later successful targeting replaces it.
        window.impAcceptanceClick?.observer.abort();
        const observer = new AbortController();
        const click = { id: ${J(interaction)}, observer, received: false, matched: false };
        window.impAcceptanceClick = click;
        document.addEventListener('click', event => {
          click.received = true;
          click.matched ||= event.composedPath().includes(element);
        }, { capture: true, signal: observer.signal });
      }
      return center;
    })()`),
    text ?? selector,
  );
  clicks.dispatching(interaction, point);
  await cdp('Input.dispatchMouseEvent', { ...point, type: 'mousePressed', button: 'left', clickCount: 1 });
  await cdp('Input.dispatchMouseEvent', { ...point, type: 'mouseReleased', button: 'left', clickCount: 1 });
  clicks.acknowledged(interaction);
  if (diagnoseInstalled) {
    // Both events of a label click have run by the release acknowledgement. The page may be
    // replaced by the click itself, so a missing or stale answer is recorded as unavailable.
    const observation = await Promise.race([
      evaluate(`(() => {
        const click = window.impAcceptanceClick;
        click?.observer.abort();
        return click && { id: click.id, received: click.received, matched: click.matched };
      })()`),
      delay(1000, undefined, { ref: false }),
    ]).catch(() => undefined);
    clicks.observed(interaction, observation);
  }
}

const J = JSON.stringify;
const DIALOG = '.connection-dialog';
const SSH = `${DIALOG} input[name="ssh-target"]`;
const SSH_HOST = `${DIALOG} input[name="ssh-host"]`;
const SSH_USER = `${DIALOG} input[name="ssh-username"]`;
const SSH_PORT = `${DIALOG} input[name="ssh-port"]`;
const SSH_ENTRY = `${DIALOG} button[name="ssh-representation"]`;
const CHECK = `${DIALOG} button[name="check-managed-connection"]`;
const CHECK_STATUS = `${DIALOG} #managed-check-status[role="status"]`;
const SETUP_PANEL = `${DIALOG} section[aria-labelledby="server-setup-heading"]`;
const SETUP_LABEL = 'Set up Imp on this server';
const CHECK_COPY = {
  progress: 'Checking connection…',
  live: 'The remote Imp node reported live state during this check.',
  down: 'The remote Imp node reported its feed is down.',
  noState: 'No usable state was received.',
  failure: 'SSH could not reach the remote Imp port.',
  cancelled: 'Connection check cancelled.',
  unreachable: 'Could not check the connection. Check your SSH setup and network, then try again.',
  timeout: 'The check timed out.',
  authentication: 'SSH sign-in failed.',
  hostVerification: 'SSH could not verify the server.',
};
const URL_FIELD = `${DIALOG} input[name="direct-url"]`;
const TOKEN = `${DIALOG} input[name="direct-token"]`;
const CODE = `${DIALOG} input[name="connection-code"]`;
const CODE_PREVIEW = `${DIALOG} [data-connection-code-preview]`;
const MANUAL = `${DIALOG} button[name="direct-manual-entry"]`;
const MANAGE = 'button[aria-label="Manage connection"]';
const MANAGER_TRIGGER = '[data-connection-manager-trigger]';
const SETUP_TRIGGER = '[data-connection-setup-trigger]';
const SAVED = 'Saved. Imp is already using this connection.';
const SAVED_PENDING = 'Saved, but not in use yet. Restart Imp to use this connection.';
const PENDING = 'Saved for next launch';
const PORT_OCCUPIED =
  'The local SSH forwarding port (8789) is in use. Stop the other tunnel or application, then try again.';
const DEFERRED_HINT = 'Open Settings → Connection → Manage to set up a connection.';
const LOCAL_STATE = 'ws://127.0.0.1:8787/state';
const FORWARD_STATE = 'ws://127.0.0.1:8789/state';
const DESTINATION = { host: '127.0.0.1', username: 'imp-fixture', port: Number(fixturePort) };
const DESTINATION_LABEL = `${DESTINATION.username}@${DESTINATION.host}:${DESTINATION.port}`;
// Fixture-only synthetic credentials; each ends in a character the pairing-token format accepts.
const TOKEN_A = 'Q'.repeat(43);
const TOKEN_B = 'g'.repeat(43);

// Failure messages must never carry configuration values, so checks pass a fixed message.
const ok = (condition, message) => assert.ok(condition, message);

const dialogText = () => evaluate(`document.querySelector(${J(DIALOG)})?.innerText ?? ''`);
const dialogShows = (text) =>
  waitFor(async () => (await dialogText()).includes(text), `dialog text: ${text}`);
const summaryShows = (heading, method, destination = '') =>
  waitFor(
    () =>
      evaluate(`Array.from(document.querySelectorAll(${J(`${DIALOG} .connection-summary > div`)}))
    .some(row => row.querySelector('dt')?.textContent.trim() === ${J(heading)}
      && row.querySelector('dd')?.textContent.trim().startsWith(${J(method)})
      && (row.querySelector('dd span')?.textContent.trim() ?? '') === ${J(destination)})`),
    `${heading} connection summary`,
  );
const dialogLacks = async (text) =>
  ok(!(await dialogText()).includes(text), `Unexpected dialog text: ${text}`);
const bodyLacks = async (text) =>
  ok(!(await evaluate(`document.body.innerText`)).includes(text), `Unexpected page text: ${text}`);
const choose = (name, value) => click(`label:has(input[name="${name}"][value="${value}"])`);
const visible = (selector) =>
  evaluate(
    `[...document.querySelectorAll(${J(selector)})].some((element) => element.getClientRects().length)`,
  );
const checked = (name) => evaluate(`document.querySelector('input[name="${name}"]:checked')?.value ?? null`);
const value = (selector) => evaluate(`document.querySelector(${J(selector)})?.value ?? null`);
const active = (selector) => evaluate(`document.activeElement?.matches(${J(selector)}) ?? false`);
const focusIs = (selector, description) => waitFor(() => active(selector), `focus on ${description}`);
const saveDisabled = () =>
  evaluate(`document.querySelector(${J(`${DIALOG} button[type="submit"]`)}).disabled`);
const noFields = async () =>
  ok(
    !(await visible(`${DIALOG} :is(input[type="text"], input[type="url"], input[type="password"])`)),
    'Unexpected connection fields',
  );
async function save() {
  // Observe a real form submission; a CDP mouse acknowledgement alone doesn't prove activation.
  const submitted = evaluate(`new Promise(resolve => {
    const form = document.querySelector('.connection-dialog form');
    const done = () => { clearTimeout(timer); resolve(true); };
    const timer = setTimeout(() => { form.removeEventListener('submit', done, true); resolve(false); }, 12000);
    form.addEventListener('submit', done, {capture: true, once: true});
  })`);
  await click(`${DIALOG} button[type="submit"]`);
  ok(await submitted, 'Save did not receive a form submission');
}

// Waits for the page replacement an action causes, whether the test or Imp itself reloads the page.
async function expectReload(action) {
  await cdp('Page.enable');
  const loaded = new Promise((resolve) => {
    function onLoad({ data }) {
      if (JSON.parse(data).method !== 'Page.loadEventFired') return;
      socket.removeEventListener('message', onLoad);
      resolve();
    }
    socket.addEventListener('message', onLoad);
  });
  await action();
  await loaded;
}

// Save and connect retires the running consumer while it handles the click, before Imp replaces the
// page through its startup path. Returns the socket index where the replacement page begins: any
// later socket of the old page would mean its consumer survived retirement.
async function saveAndConnect(label = 'Save and connect') {
  let start;
  await expectReload(async () => {
    const clicked = evaluate(`new Promise(resolve => {
      const done = () => { clearTimeout(timer); resolve(true); };
      const timer = setTimeout(() => { document.removeEventListener('click', done, true); resolve(false); }, 12000);
      document.addEventListener('click', done, {capture: true, once: true});
    })`);
    await click(`${DIALOG} button`, label);
    ok(await clicked, `${label} did not receive a click`);
    start = network.created.length;
  });
  await waitFor(() => visible('button[aria-label="Settings"]'), 'the replacement HUD');
  ok(!(await visible(DIALOG)), 'The replacement page reopened the connection manager');
  return start;
}

// Distinguishes the current page from a replacement without touching the page.
const pageId = () => evaluate('performance.timeOrigin');
const cancel = () => click(`${DIALOG} button`, 'Cancel');

const rawConfig = () => readFileSync(tunnelConfig, 'utf8');
const config = () => JSON.parse(rawConfig());
const configIs = (expected) => {
  const saved = config();
  return (
    ['mode', 'sshTarget', 'remoteUrl', 'pairingToken'].every(
      (name) => (saved[name] ?? null) === (expected[name] ?? null),
    ) && isDeepStrictEqual(saved.sshDestination, expected.sshDestination)
  );
};
const bytesAre = (expected) => rawConfig() === expected;

async function assertNoSecrets(secrets = [], typing = false) {
  const forbidden = secrets.flatMap((secret) => [
    secret,
    createHash('sha256').update(secret).digest('hex'),
    createHash('sha256').update(secret).digest('base64url'),
  ]);
  const leaked = await evaluate(`(() => {
    const passwords = [...document.querySelectorAll('input[type="password"]')];
    const text = [document.body.innerText, ...Array.from(document.querySelectorAll('input:not([type=password])'), el => el.value)].join('\\n');
    return ${J(forbidden)}.some(value => text.includes(value)) || (${J(!typing)} && passwords.some(field => field.value !== ''));
  })()`);
  ok(!leaked, 'A credential or digest is visible in the page');
}

// Real key events: key name, virtual key code, optional text that makes the browser treat it as typing.
const KEYS = { Tab: [9], Enter: [13, '\r'], Escape: [27], Backspace: [8], ' ': [32, ' ', 'Space'] };
async function press(name, shift = false) {
  clicks.keyboard();
  const [windowsVirtualKeyCode, text, code = name] = KEYS[name];
  const modifiers = shift ? 8 : 0;
  const base = { key: name, code, windowsVirtualKeyCode, modifiers };
  await cdp('Input.dispatchKeyEvent', { ...base, type: text ? 'keyDown' : 'rawKeyDown', text });
  await cdp('Input.dispatchKeyEvent', { ...base, type: 'keyUp' });
}

async function typeInto(selector, text) {
  await click(selector);
  await evaluate(`document.querySelector(${J(selector)}).select()`);
  if (text) await cdp('Input.insertText', { text });
  else await press('Backspace');
}

// Every visible dialog control must be reachable inside the HUD window and its dialog.
async function assertFits() {
  await waitFor(async () => {
    await syncBrowserViewport();
    return evaluate(`(() => {
    const dialog = document.querySelector(${J(DIALOG)}).getBoundingClientRect();
    const within = (box, outer) => box.left >= outer.left - 1 && box.right <= outer.right + 1 &&
      box.top >= outer.top - 1 && box.bottom <= outer.bottom + 1;
    const nativeSize = window.managedCheckFixture?.size?.Logical;
    const viewport = {left: 0, top: 0, right: innerWidth, bottom: innerHeight};
    if (!within(dialog, viewport)) return false;
    if (${J(browser)} && (!nativeSize || nativeSize.width !== Math.ceil(dialog.width) ||
      nativeSize.height !== Math.ceil(dialog.height))) return false;
    if (${J(phase === 'managed-diagnostic' || phase === 'server-setup-ui')} &&
      (Math.abs(innerWidth - dialog.width) > 1 || Math.abs(innerHeight - dialog.height) > 2)) return false;
    const scrollRegion = document.querySelector(${J(SETUP_PANEL)});
    const scrollsVertically = scrollRegion &&
      /^(auto|scroll)$/.test(getComputedStyle(scrollRegion).overflowY) &&
      scrollRegion.scrollHeight > scrollRegion.clientHeight;
    if (scrollsVertically && (scrollRegion.scrollWidth > scrollRegion.clientWidth + 1 ||
      !within(scrollRegion.getBoundingClientRect(), dialog))) return false;
    for (const control of document.querySelectorAll(${J(DIALOG)} + ' :is(input, button, summary, #managed-check-help, #managed-check-status), ' + ${J(SETUP_PANEL)} + ' :is(a, textarea)')) {
      if (!control.getClientRects().length) continue;
      // The native window resizes asynchronously when the selected form changes.
      const box = control.getBoundingClientRect();
      if (scrollsVertically && scrollRegion.contains(control)) {
        const content = scrollRegion.getBoundingClientRect();
        if (box.left < content.left - 1 || box.right > content.right + 1) return false;
        continue;
      }
      if (!within(box, viewport) || !within(box, dialog)) return false;
    }
    return true;
      })()`);
  }, 'the manager and its controls to fit the native window');
}

async function screenshot(filename) {
  await assertFits();
  if (!screenshotDirectory) return;
  const clip = browser
    ? await evaluate(`(() => {
      const { x, y, width, height } = document.querySelector(${J(DIALOG)}).getBoundingClientRect();
      return { x, y, width, height, scale: 1 };
    })()`)
    : undefined;
  const { data } = await cdp('Page.captureScreenshot', { format: 'png', clip });
  writeFileSync(join(screenshotDirectory, filename), Buffer.from(data, 'base64'), { flag: 'wx' });
}

async function openSettings() {
  if (await visible(MANAGE)) return;
  await click('button[aria-label="Settings"]');
  await waitFor(() => visible(MANAGE), 'the settings panel');
}

async function closeSettings() {
  if (await visible(MANAGE)) await click('button[aria-label="Close settings"]');
  await waitFor(async () => !(await visible(MANAGE)), 'the settings panel to close');
}

// `via` is the control the user would press: the first-use/recovery button or Settings → Manage.
async function openManager(via = 'settings') {
  if (via === 'setup') {
    await click(SETUP_TRIGGER);
  } else {
    await openSettings();
    await click(MANAGE);
  }
  await waitFor(
    () => evaluate(`document.querySelector(${J(DIALOG)})?.contains(document.activeElement)`),
    'focus inside the connection manager',
  );
  await waitFor(
    () => evaluate(`!!document.querySelector(${J(`${DIALOG} :is(.connection-summary, .error)`)})`),
    'the connection manager to load',
  );
  await assertFits();
}

// `how` varies the keyboard and pointer paths; focus must return to the control that opened the manager.
async function closeManager(how, returnTo) {
  if (how === 'escape') await press('Escape');
  else if (how === 'title') await click(`${DIALOG} button[aria-label="Close connection settings"]`);
  else await click(`${DIALOG} button`, 'Close');
  await waitFor(() => evaluate(`!document.querySelector(${J(DIALOG)})`), 'the manager to close');
  await focusIs(returnTo, 'the control that opened the manager');
}

async function setView(layout, theme) {
  await openSettings();
  await choose('display-mode', layout);
  await openSettings(); // Pointer selection of a different layout closes Settings.
  await waitFor(async () => (await checked('display-mode')) === layout, `${layout} layout`);
  await choose('theme', theme);
  await waitFor(
    async () =>
      (await checked('theme')) === theme &&
      (theme === 'system' || (await evaluate(`document.documentElement.dataset.theme`)) === theme),
    `${theme} theme`,
  );
}

// Cover both window geometries and both explicit appearances without replaying every
// transport edit in four identical forms.
async function eachView(check) {
  for (const [layout, theme, closer] of [
    ['compact', 'light', 'title'],
    ['expanded', 'dark', 'escape'],
  ]) {
    await setView(layout, theme);
    await openManager();
    await check();
    await closeManager(closer, MANAGER_TRIGGER);
  }
  await setView('expanded', 'system');
  await closeSettings();
}

async function chooseExternal() {
  await choose('client-location', 'remote');
  if (!(await evaluate(`document.querySelector(${J(`${DIALOG} details`)}).open`))) {
    await click(`${DIALOG} summary`, 'Advanced');
  }
  await choose('remote-method', 'external');
  await waitFor(async () => (await checked('remote-method')) === 'external', 'the External choice');
}

async function assertInvalid(message, selector) {
  await dialogShows(message);
  await focusIs(`${selector}[aria-invalid="true"]`, 'the invalid field');
  await assertFits();
}

async function tabWrap() {
  const footer = `${DIALOG} .form-actions:not(.check-actions) > button:last-child`;
  for (let step = 0; step < 40 && !(await active(footer)); step++) await press('Tab');
  ok(await active(footer), 'Tab did not reach the last dialog control');
  await press('Tab');
  await focusIs(`${DIALOG} button[aria-label="Close connection settings"]`, 'the first dialog control');
  await press('Tab', true);
  await focusIs(footer, 'the last dialog control');
}

const startCheck = () => click(CHECK, 'Check connection');
const checkReady = () => visible(`${CHECK}:enabled:not([aria-disabled=true])`);
const status = () => evaluate(`document.querySelector(${J(CHECK_STATUS)})?.textContent ?? null`);
const checkShows = (copy) =>
  waitFor(async () => (await status())?.startsWith(copy), `Managed check status "${copy}"`);

async function fontMetrics(pixels) {
  // Changes CSS rem metrics only; it is not native DPI or browser zoom.
  await evaluate(`document.documentElement.style.fontSize = ${J(`${pixels}px`)}`);
  ok(
    await evaluate(`getComputedStyle(document.documentElement).fontSize === ${J(`${pixels}px`)}`),
    'The requested fixture font metrics did not apply',
  );
}

async function assertCheckLines(minimum = 2) {
  await assertFits();
  const { lines, contained } = await evaluate(`(() => {
    const status = document.querySelector(${J(CHECK_STATUS)});
    const box = status.getBoundingClientRect();
    const text = new Range();
    text.selectNodeContents(status);
    const lines = [...text.getClientRects()];
    return {lines: lines.length, contained: lines.every(line =>
      line.left >= box.left - 1 && line.right <= box.right + 1 &&
      line.top >= box.top - 1 && line.bottom <= box.bottom + 1)};
  })()`);
  ok(contained, 'Diagnostic feedback extended outside its status region');
  ok(lines >= minimum, `Expected at least ${minimum} diagnostic text lines, observed ${lines}`);
  return lines;
}

async function tabTo(selector) {
  for (let step = 0; step < 40 && !(await active(selector)); step++) await press('Tab');
  ok(await active(selector), 'Tab did not reach the Managed check control');
}

async function structured(host, username, port) {
  await click(SSH_ENTRY, 'Use server and username');
  await typeInto(SSH_HOST, host);
  await typeInto(SSH_USER, username);
  await typeInto(SSH_PORT, String(port ?? ''));
}

async function hudShows(name, hp) {
  await waitFor(
    () =>
      evaluate(`(() => {
        const name = document.querySelector('.identity > span:last-child, .compact-name');
        return name?.textContent === ${J(name)} &&
          !!document.querySelector(${J(`.vital [aria-label="HP: ${hp} of 100"]`)}) &&
          !!document.querySelector('.indicator.up');
      })()`),
    'the running HUD character and fresh vitals',
  );
}

const reloadPage = () => expectReload(() => cdp('Page.reload'));

async function closeBrowser() {
  // The exact nonce page has already been verified; close only its disposable browser.
  const response = await fetch(`${endpoint}/json/version`, { signal: AbortSignal.timeout(1000) });
  const { webSocketDebuggerUrl } = await response.json();
  assert.equal(new URL(webSocketDebuggerUrl).host, new URL(endpoint).host);
  const browserSocket = new WebSocket(webSocketDebuggerUrl);
  const closed = new Promise((resolve) => {
    browserSocket.addEventListener(
      'open',
      () => {
        browserSocket.send(JSON.stringify({ id: 1, method: 'Browser.close' }));
      },
      { once: true },
    );
    browserSocket.addEventListener('close', resolve, { once: true });
    browserSocket.addEventListener('error', resolve, { once: true });
  });
  await Promise.race([closed, delay(3000, undefined, { ref: false })]);
  browserSocket.close();
}

async function browserManaged() {
  const probe = (expression) => evaluate(`window.managedCheckFixture.${expression}`);
  const finish = (result) => probe(`checks.at(-1).resolve(${J(result)})`);
  const action = '.action-btn';
  const initial = 'Browser Active Fixture';
  await hudShows(initial, 67);
  await setView('expanded', 'dark');
  await openManager();
  await summaryShows('In use', 'Server login', 'imp-browser-fixture');
  ok(
    await evaluate(`(() => {
      const check = document.querySelector(${J(CHECK)});
      const help = document.getElementById(check?.getAttribute('aria-describedby'));
      return !!help?.textContent.trim();
    })()`),
    'The Check button has no accessible help',
  );
  ok((await probe('checks.length')) === 0, 'Opening Managed automatically invoked a check');
  await typeInto(SSH, '-invalid');
  await startCheck();
  await focusIs(`${SSH}[aria-invalid="true"]`, 'the invalid SSH target field');
  ok(
    await evaluate(`(() => {
      const field = document.querySelector(${J(SSH)});
      return field.getAttribute('aria-describedby')?.split(/\\s+/).includes('connection-field-error')
        && !!document.getElementById('connection-field-error')?.textContent.trim();
    })()`),
    'The invalid SSH target does not have an accessible error description',
  );
  await assertFits();
  ok((await probe('checks.length')) === 0, 'An invalid draft crossed the IPC boundary');
  await closeManager('escape', MANAGER_TRIGGER);
  await closeSettings();

  // Pending action belongs to the running HUD and must survive a diagnostic result.
  await click(action, 'Synthetic action');
  await visibleText('Forwarding “Synthetic action”…');
  await openManager();
  await tabTo(CHECK);
  await press('Enter');
  await checkShows(CHECK_COPY.progress);
  const request = await probe('checks[0].args');
  ok(
    Number.isSafeInteger(request?.requestId) &&
      request.requestId > 0 &&
      isDeepStrictEqual(request.destination, { sshTarget: 'imp-browser-fixture' }),
    'Keyboard activation did not cross IPC with the alias and request ID',
  );
  await tabTo(CHECK);
  await press('Enter');
  ok((await probe('checks.length')) === 1, 'A pending check was invoked again');
  await finish('live');
  await checkShows(CHECK_COPY.live);
  await closeManager('escape', MANAGER_TRIGGER);
  await closeSettings();
  await visibleText('Forwarding “Synthetic action”…');
  ok(
    await evaluate(`document.querySelector(${J(action)}).disabled`),
    'Checking released a pending HUD action',
  );
  await probe('finishAction()');
  await visibleText('Forwarded to the game client.');
  await probe('publish(68, 2)');
  await hudShows(initial, 68);

  // Simulated native commands stop only when explicitly released by this driver.
  await openManager();
  await tabTo(CHECK);
  await press('Enter');
  await checkShows(CHECK_COPY.progress);
  const next = await probe('checks.at(-1).args.requestId');
  ok(next > request.requestId, 'The check request ID did not increase');
  await press('Tab');
  await press(' ');
  await checkShows('Cancelling check…');
  await focusIs(CHECK, 'Check connection after cancel');
  ok(
    await probe(`cancellations.at(-1).requestId === ${J(next)}`),
    'Cancel did not address the active request',
  );
  await finish('cancelled');
  await checkShows(CHECK_COPY.cancelled);
  await startCheck();
  await checkShows(CHECK_COPY.progress);
  const edited = await probe('checks.at(-1).args.requestId');
  await structured('192.0.2.7', 'fixture-user', 2222);
  await checkShows('Finishing previous check…');
  ok(
    await probe(`cancellations.at(-1).requestId === ${J(edited)}`),
    'Changing representation did not cancel the old check',
  );
  await finish('live');
  await waitFor(checkReady, 'the edited server login to become checkable');
  ok((await status()) === '', 'An obsolete result appeared for the edited draft');
  await startCheck();
  await checkShows(CHECK_COPY.progress);
  await tabTo(CHECK);
  await press('Tab');
  await press(' ');
  await checkShows('Cancelling check…');
  await finish('live'); // An ordinary result racing explicit Cancel is not a cancellation acknowledgement.
  await waitFor(checkReady, 'a checkable draft after discarding the racing result');
  ok((await status()) === '', 'The racing result appeared after explicit Cancel');
  await startCheck();
  await checkShows(CHECK_COPY.progress);
  const closing = await probe('checks.at(-1).args');
  ok(
    isDeepStrictEqual(closing.destination, {
      sshDestination: { host: '192.0.2.7', username: 'fixture-user', port: 2222 },
    }),
    'Structured Check did not send the unsaved server login',
  );
  await closeManager('escape', MANAGER_TRIGGER);
  ok(
    await probe(`cancellations.at(-1).requestId === ${J(closing.requestId)}`),
    'Escape did not cancel the active request',
  );
  await openManager();
  await checkShows('Finishing previous check…');
  await finish('down');
  await waitFor(checkReady, 'the reopened dialog to become checkable');
  ok(
    (await status()) === '' && (await value(SSH)) === 'imp-browser-fixture',
    'Closing persisted a draft or leaked an old result',
  );
  await closeManager('footer', MANAGER_TRIGGER);

  for (const pixels of [16, 20]) {
    await fontMetrics(pixels);
    for (const layout of ['compact', 'expanded']) {
      for (const theme of ['light', 'dark']) {
        await setView(layout, theme);
        await openManager();
        await structured('192.0.2.7', 'fixture-user', 2222);
        await waitFor(checkReady, 'a checkable browser server login');
        await assertFits();
        const prefix = `browser-managed-${layout}-${theme}-${pixels}`;
        if (pixels === 16 && layout === 'compact' && theme === 'light')
          await screenshot(`${prefix}-ready.png`);
        await startCheck();
        await checkShows(CHECK_COPY.progress);
        await assertFits();
        if (pixels === 16 && layout === 'compact' && theme === 'light')
          await screenshot(`${prefix}-progress.png`);
        const live = layout === 'expanded' && theme === 'dark';
        const noState = layout === 'compact' && theme === 'dark';
        await finish(live ? 'live' : noState ? 'no_usable_state' : 'forwarding_unavailable');
        await checkShows(live ? CHECK_COPY.live : noState ? CHECK_COPY.noState : CHECK_COPY.failure);
        await assertFits();
        if (!live && !noState) await assertCheckLines();
        if (pixels === 20 && theme === 'dark') await screenshot(`${prefix}-${live ? 'live' : 'no-live'}.png`);
        if (pixels === 20 && layout === 'expanded' && theme === 'light')
          await screenshot(`${prefix}-failure.png`);
        await tabWrap();
        await closeManager('footer', MANAGER_TRIGGER);
      }
    }
  }
  const restartRequired =
    'Imp could not confirm that a connection check stopped. Quit and reopen Imp before checking or saving connections.';
  await openManager();
  await startCheck();
  await checkShows(CHECK_COPY.progress);
  await tabTo(CHECK);
  await press('Tab');
  await press(' ');
  await checkShows('Cancelling check…');
  await finish('retirement_unconfirmed');
  await dialogShows(restartRequired);
  await assertFits();
  await screenshot('browser-managed-expanded-dark-20-restart-required.png');
  ok((await status()) === '', 'Unconfirmed retirement appeared as an ordinary check result');
  await closeManager('footer', MANAGER_TRIGGER);
  await visibleText(restartRequired);
  await openManager();
  await typeInto(SSH, 'imp-browser-alternate');
  await dialogShows(restartRequired);
  ok(!(await checkReady()) && (await saveDisabled()), 'Unconfirmed retirement allowed check or save');
  await closeManager('footer', MANAGER_TRIGGER);
  await closeSettings();
  await hudShows(initial, 68);
  ok(
    await evaluate(`(() => {
      const { saves, actions, sockets, closed } = window.managedCheckFixture;
      return saves === 0 && actions.length === 1 && actions[0].command === 'fixture_action' &&
        actions[0].context.session === 'browser_fixture' &&
        JSON.stringify(sockets) === '["/state","/action"]' && JSON.stringify(closed) === '["/action"]';
    })()`),
    'A check saved settings, submitted another action, or replaced the running consumer',
  );
}

async function installedManagedDiagnostic() {
  const { host, username, port, alias, runningName, runningHp, diagnosticName } = JSON.parse(
    readFileSync(join(diagnosticFixture, 'manifest.json'), 'utf8'),
  );
  const eventLog = join(diagnosticFixture, 'events.log');
  const events = () => readFileSync(eventLog, 'utf8').split(/\r?\n/);
  const count = (event) => events().filter((line) => line === event).length;
  const traffic = (event, expected) =>
    waitFor(() => count(event) === expected, 'the expected installed fixture traffic');
  async function command(name) {
    const ack = `COMMAND ${name}`;
    const before = count(ack);
    appendFileSync(join(diagnosticFixture, 'commands.log'), `${name}\n`);
    await traffic(ack, before + 1);
  }
  async function observeSsh(check) {
    // B is held until PowerShell acquires a handle to this desktop's exact SSH child.
    const request = join(diagnosticFixture, `ssh-check-${check}`);
    writeFileSync(request, '');
    await waitFor(() => existsSync(`${request}.observed`), 'the held SSH child to be observed');
    return () => waitFor(() => existsSync(`${request}.retired`), 'the exact SSH child to retire');
  }
  const before = readFileSync(tunnelConfig);
  const expectedRunning = config().sshTarget;
  // A page reload legitimately replaces the HUD consumer once; checks never do.
  let pages = 1;
  const assertUnchanged = async () => {
    await summaryShows('In use', 'Server login', expectedRunning);
    await dialogLacks(PENDING);
    await dialogLacks(diagnosticName);
    ok(readFileSync(tunnelConfig).equals(before), 'The diagnostic changed saved connection bytes');
    ok(
      count('A OPEN /state') === pages && count('A CLOSED /state') === pages - 1,
      'The diagnostic replaced the active consumer',
    );
  };
  // Both real relay backends must have retained live data and a registered, idle action consumer.
  for (const backend of ['A', 'B']) {
    await traffic(`${backend} FIXTURE OPEN /ingest`, 1);
    await traffic(`${backend} FIXTURE OPEN /action-consumer`, 1);
    await traffic(`${backend} FIXTURE READY live retained=2`, 1);
  }
  await traffic('A OPEN /state', 1);
  // The existing desktop node supervisor probes 8787 even before the first diagnostic.
  const nodeHealth = `B REQUEST /healthz owner=${desktopPid}`;
  await waitFor(() => count(nodeHealth) > 0, 'the held desktop process to probe its local node port');
  await setView('expanded', 'dark');
  await closeSettings();
  await hudShows(runningName, runningHp);
  const feedback = () => evaluate(`document.querySelector('.action-feedback-region')?.textContent.trim()`);
  ok((await feedback()) === '', 'The installed HUD did not start with idle action feedback');
  await openManager();
  await summaryShows('In use', 'Server login', expectedRunning);
  ok(count('B OPEN /state') === 0, 'Opening Managed contacted the draft backend');
  await typeInto(SSH, alias);
  await waitFor(checkReady, 'the installed alias draft check control');
  await screenshot('managed-check-ready.png');
  await tabTo(CHECK);
  await press('Enter');
  await checkShows(CHECK_COPY.progress);
  await traffic('B OPEN /state', 1);
  const liveRetired = await observeSsh(1);
  await screenshot('managed-check-progress.png');
  await command('update');
  await traffic('A UPDATED', 1);
  await command('live');
  await checkShows(CHECK_COPY.live);
  await traffic('B CLOSED /state', 1);
  await liveRetired();
  await screenshot('managed-check-live.png');
  await assertUnchanged();
  await closeManager('escape', MANAGER_TRIGGER);
  await closeSettings();
  await hudShows(runningName, runningHp + 1);
  await bodyLacks(diagnosticName);
  ok((await feedback()) === '', 'Checking changed installed HUD action feedback');

  await fontMetrics(20);
  await setView('compact', 'light');
  await openManager();
  await structured(host, username, port);
  // The real relay captures startup status when B subscribes, not when its held writer is released.
  await command('down');
  await command('hold');
  await startCheck();
  await checkShows(CHECK_COPY.progress);
  await traffic('B OPEN /state', 2);
  const downRetired = await observeSsh(2);
  await command('update');
  await traffic('A UPDATED', 2);
  await command('release');
  await checkShows(CHECK_COPY.down);
  await downRetired();
  await traffic('B CLOSED /state', 2);
  await assertUnchanged();
  await assertCheckLines();
  await screenshot('managed-check-no-live.png');
  await tabWrap();
  await command('hold');
  await startCheck();
  await checkShows(CHECK_COPY.progress);
  await traffic('B OPEN /state', 3);
  const cancelledRetired = await observeSsh(3);
  await command('update');
  await traffic('A UPDATED', 3);
  await tabTo(CHECK);
  await press('Tab');
  await press(' ');
  await checkShows(CHECK_COPY.cancelled);
  await traffic('B CLOSED /state', 3);
  await cancelledRetired();
  await assertUnchanged();
  await focusIs(CHECK, 'Check connection after cancel');

  // A held check outlives a manual reload: the new page restores native admission, so checks and
  // saves stay blocked until that exact check retires.
  await command('hold');
  await startCheck();
  await checkShows(CHECK_COPY.progress);
  await traffic('B OPEN /state', 4);
  const reloadedRetired = await observeSsh(4);
  await reloadPage();
  await openManager();
  await checkShows('Finishing previous check…');
  ok(await saveDisabled(), 'A reloaded page could save while an earlier check was retiring');
  ok(!(await checkReady()), 'A reloaded page could start a check while an earlier check was retiring');
  await command('release');
  await reloadedRetired();
  await traffic('B CLOSED /state', 4);
  await waitFor(checkReady, 'the reloaded page to admit checks after the earlier check retired');
  ok(!(await saveDisabled()), 'The reloaded page kept saving blocked after the check retired');
  pages = 2;
  await traffic('A CLOSED /state', 1);
  await traffic('A OPEN /state', 2);
  await assertUnchanged();

  await fontMetrics(16);
  await structured(host, username, fixturePort);
  await startCheck();
  await checkShows(CHECK_COPY.unreachable);
  await assertUnchanged();
  const normalLines = await assertCheckLines(1);
  await screenshot('managed-check-failure.png');
  await fontMetrics(20);
  const enlargedLines = await assertCheckLines();
  process.stdout.write(
    `Installed failure feedback contained: normal=${normalLines} lines, enlarged=${enlargedLines} lines\n`,
  );
  await closeManager('footer', MANAGER_TRIGGER);
  await closeSettings();
  await hudShows(runningName, runningHp + 3);
  await command('update');
  await hudShows(runningName, runningHp + 4);
  await bodyLacks(diagnosticName);
  await click('button[aria-label="Actions"]');
  ok((await feedback()) === '', 'Checking changed installed HUD action feedback');
  await click('button[aria-label="Close actions"]');
  ok(readFileSync(tunnelConfig).equals(before), 'The diagnostic changed saved connection bytes');
  ok(
    count('A OPEN /state') === pages &&
      count('A CLOSED /state') === pages - 1 &&
      count('B OPEN /state') === 4 &&
      count('B CLOSED /state') === 4,
    'The diagnostic replaced the active consumer or left a temporary consumer open',
  );
  ok(
    !events().some((line) => line.startsWith('B REQUEST /healthz') && line !== nodeHealth),
    'B received a health request not attributable to the desktop node supervisor',
  );
  ok(
    !events().some(
      (line) =>
        line !== nodeHealth &&
        /^[AB] (?:DISPATCH\b|REQUEST\b|MESSAGE\b|(?:OPEN|CLOSED) (?!\/state$))/.test(line),
    ),
    'The installed diagnostic sent a client message, used an unexpected route, or dispatched an action',
  );
  process.stdout.write(
    `Installed route audit: ${count(nodeHealth)} desktop health probes; B diagnostic /state only\n`,
  );
}

// Direct connection codes: synthetic loopback endpoints only; nothing here is ever contacted.
const CODE_PORT = Number(fixturePort) || 9443;
const ENDPOINT_A = `wss://127.0.0.1:${CODE_PORT}/state`;
const ENDPOINT_B = `wss://127.0.0.2:${CODE_PORT}/state`;
const codeFor = (endpoint, token) => `imp1.${Buffer.from(endpoint).toString('base64url')}.${token}`;
const CODE_A = codeFor(ENDPOINT_A, TOKEN_A);
const CODE_B = codeFor(ENDPOINT_B, TOKEN_B);
const SHOT = browser ? 'browser-direct' : 'installed-code';
const directCodes = () =>
  JSON.parse(
    readFileSync(new URL('../tests/fixtures/direct-connection-codes.json', import.meta.url), 'utf8'),
  );
// Anything long enough to be a code or token must never be rendered; short fixtures would match unrelated text.
const codeSecrets = () => [
  CODE_A,
  TOKEN_A,
  CODE_B,
  TOKEN_B,
  ...directCodes()
    .invalid.map(({ code }) => code.trim())
    .filter((code) => code.length >= 40),
];

const manualOpen = () => visible(URL_FIELD);
async function showManual() {
  if (!(await manualOpen())) await click(MANUAL);
  await waitFor(manualOpen, 'the manual Direct fields');
  ok(!(await visible(CODE)), 'The code field stayed visible beside the manual fields');
}
async function showCode() {
  if (!(await visible(CODE))) await click(MANUAL);
  await waitFor(() => visible(CODE), 'the connection code field');
  ok(!(await manualOpen()), 'Manual fields stayed visible beside the code field');
}
const previewIs = (endpoint) =>
  waitFor(
    async () =>
      (await evaluate(`document.querySelector(${J(CODE_PREVIEW)})?.textContent ?? ''`)).includes(endpoint),
    'the connection code preview',
  );
const persisted = () =>
  browser ? evaluate(`({...window.managedCheckFixture.store})`) : Promise.resolve(config());
async function storedIs(expected) {
  const saved = await persisted();
  return ['mode', 'remoteUrl', 'pairingToken'].every(
    (name) => (saved[name] || null) === (expected[name] || null),
  );
}
const savedShows = () =>
  waitFor(async () => {
    const text = await dialogText();
    return text.includes(SAVED) || text.includes(SAVED_PENDING);
  }, 'the saved confirmation');

// Installed gate only, on the isolated fresh runner: synthetic text reaches the clipboard through stdin
// (never argv or the environment) and is always cleared afterwards.
let clipboardUsed = false;
function powershell(script, input) {
  const run = spawnSync('powershell.exe', ['-NoProfile', '-NonInteractive', '-STA', '-Command', script], {
    input,
    stdio: ['pipe', 'ignore', 'ignore'],
    timeout: 20_000,
  });
  return run.status === 0;
}
// Only a disposable GitHub-hosted runner, or an explicit disposable-playtest consent, may have its clipboard touched.
const clipboardAllowed = () =>
  (process.env.GITHUB_ACTIONS === 'true' && process.env.IMP_ACCEPTANCE_RUNNER === 'github-hosted') ||
  process.env.IMP_DISPOSABLE_PLAYTEST === '1';
function setClipboard(text) {
  ok(clipboardAllowed(), 'Refusing to modify the clipboard outside a disposable hosted runner');
  clipboardUsed = true;
  ok(
    powershell(
      '[Console]::InputEncoding = [Text.UTF8Encoding]::new($false); Set-Clipboard -Value ([Console]::In.ReadToEnd())',
      text,
    ),
    'The synthetic clipboard text could not be set',
  );
}
function clearClipboard() {
  return powershell(
    'Add-Type -AssemblyName System.Windows.Forms; [Windows.Forms.Clipboard]::Clear(); if ([Windows.Forms.Clipboard]::ContainsText()) { exit 3 }',
  );
}

async function openDirectCode() {
  await openManager();
  await choose('client-location', 'remote');
  await choose('remote-method', 'direct');
  await showCode();
  ok(!(await visible(CHECK)), 'Direct offered a Managed check');
  ok((await value(CODE)) === '', 'The connection code field was prefilled');
  ok(
    await evaluate(`document.querySelector(${J(CODE)}).type === 'password'`),
    'The connection code is not masked',
  );
}

const previewText = () => evaluate(`document.querySelector(${J(CODE_PREVIEW)})?.textContent.trim() ?? null`);
const fixtureSaves = () => (browser ? evaluate('window.managedCheckFixture.saves') : 0);

// Installed: the code goes through the real clipboard and a real Ctrl+V key event on the focused field.
// Controlled browser: a synthetic ClipboardEvent on that field, i.e. a simulated user-initiated paste.
async function pasteCode(text) {
  await click(CODE);
  await focusIs(CODE, 'the connection code field');
  if (browser) {
    await evaluate(`(() => {
      const data = new DataTransfer();
      data.setData('text/plain', ${J(text)});
      document.querySelector(${J(CODE)}).dispatchEvent(
        new ClipboardEvent('paste', { clipboardData: data, bubbles: true, cancelable: true }));
    })()`);
    return;
  }
  setClipboard(text);
  const base = { key: 'v', code: 'KeyV', windowsVirtualKeyCode: 86, modifiers: 2 };
  // `commands` makes the key event run the editor's Paste command, as the platform shortcut does.
  await cdp('Input.dispatchKeyEvent', { ...base, type: 'rawKeyDown', commands: ['paste'] });
  await cdp('Input.dispatchKeyEvent', { ...base, type: 'keyUp' });
}

// A rejected code focuses its field, explains itself without echoing it, leaves no field text or preview, and writes nothing.
async function expectRejected(before, savesBefore, description) {
  await waitFor(
    () => evaluate(`!!document.querySelector(${J(`${DIALOG} #connection-field-error`)})?.textContent.trim()`),
    `a rejection for ${description}`,
  );
  await focusIs(`${CODE}[aria-invalid="true"]`, 'the invalid connection code');
  ok(
    await evaluate(
      `document.querySelector(${J(CODE)}).getAttribute('aria-describedby')?.split(/\\s+/).includes('connection-field-error')`,
    ),
    'The invalid connection code has no accessible error description',
  );
  ok((await value(CODE)) === '', 'A rejected connection code stayed in the field');
  ok((await previewText()) === '', 'A rejected connection code produced a preview');
  await assertNoSecrets(codeSecrets(), true);
  ok(await storedIs(before), 'A rejected connection code changed settings');
  ok((await fixtureSaves()) === savesBefore, 'A rejected connection code crossed IPC');
}

// The installed gate pastes a declared representative subset: NUL cannot round-trip the Windows Unicode
// clipboard and each paste costs a PowerShell start. The full fixture runs in the browser and renderer/native tests.
const INSTALLED_INVALID = ['unsupported version', 'oversized before trimming', 'decoded newline'];
// No fixture holds a raw newline inside the code, so build one from the valid synthetic code.
const embeddedNewline = { name: 'embedded newline', code: `${CODE_A.slice(0, 20)}\n${CODE_A.slice(20)}` };

// Each selected invalid input is pasted (the handler clears the field) and then submitted empty.
async function rejectInvalidCodes() {
  const before = await persisted();
  const savesBefore = await fixtureSaves();
  const { invalid } = directCodes();
  const cases = browser ? invalid : invalid.filter(({ name }) => INSTALLED_INVALID.includes(name));
  ok(
    browser || cases.length === INSTALLED_INVALID.length,
    'The installed invalid subset is missing a fixture',
  );
  let first = true;
  for (const { name, code } of [...cases, embeddedNewline]) {
    if (code !== '') {
      await pasteCode(code);
      await expectRejected(before, savesBefore, `pasted fixture ${name}`);
      if (first) await screenshot(`${SHOT}-invalid-code.png`);
      first = false;
    }
    await save();
    await expectRejected(before, savesBefore, `submitted fixture ${name}`);
  }
}

// Route without saved Direct credentials: errors, manual fallback, paste, preview, save.
async function codeNew() {
  const secrets = codeSecrets();
  await openDirectCode();
  await rejectInvalidCodes();

  await typeInto(CODE, '');
  await showManual(); // Fallback must start blank and must not inherit the rejected code.
  ok((await value(URL_FIELD)) === '' && (await value(TOKEN)) === '', 'Manual fallback was prefilled');
  await assertNoSecrets(secrets);
  await showCode();
  ok((await value(CODE)) === '', 'Returning to the connection code kept a rejected code');

  if (browser) {
    for (const { code, endpoint, token } of directCodes().valid) {
      await pasteCode(code);
      await previewIs(endpoint);
      await assertNoSecrets([code.trim(), token], true);
    }
    await typeInto(CODE, '');
    ok((await previewText()) === '', 'Clearing the code left a preview');
  }

  await pasteCode(` \t${CODE_A}\r\n`); // Outer whitespace from a paste is tolerated.
  await previewIs(ENDPOINT_A);
  await assertNoSecrets(secrets, true);
  const invalid = directCodes().invalid.find(({ code }) => code !== '');
  const unchanged = await persisted();
  const savesBefore = await fixtureSaves();
  await pasteCode(invalid.code); // A new invalid code replaces a valid one: no stale preview or saved code.
  await expectRejected(unchanged, savesBefore, 'an invalid code pasted after a valid one');
  await pasteCode(CODE_A);
  await previewIs(ENDPOINT_A);
  await dialogLacks('This connection code is not valid');
  await previewIs(ENDPOINT_A);
  await assertNoSecrets(secrets, true);
  await screenshot(`${SHOT}-preview.png`);
  const before = await persisted();
  if (browser) {
    await evaluate(`window.managedCheckFixture.failNextSave = 'Imp could not save the connection.'`);
    await save();
    await waitFor(() => visible(`${DIALOG} .error`), 'the native save error');
    await assertNoSecrets(secrets, true);
    ok(await storedIs(before), 'A failed save changed settings');
  }
  if (browser) {
    // The controlled browser simulates an intact route that saved but did not activate.
    // Installed phases below exercise live native outcomes.
    await save();
    await savedShows();
    await dialogShows(PENDING);
  } else {
    // From Local, the code connects at once; its offline endpoint stays selected without fallback.
    const start = await saveAndConnect();
    await waitFor(() => socketsTo(ENDPOINT_A, start).length > 0, 'the Direct consumer');
    ok(onlySocketsTo(ENDPOINT_A, start), 'The Direct page contacted another endpoint');
    await openManager();
    await summaryShows('In use', 'Remote Imp credentials', ENDPOINT_A);
    await dialogLacks(PENDING);
  }
  ok(
    await storedIs({ mode: 'direct', remoteUrl: ENDPOINT_A, pairingToken: TOKEN_A }),
    'The connection code was not saved',
  );
  await assertNoSecrets(secrets); // Saved fields are cleared; nothing is echoed.
  await screenshot(`${SHOT}-saved.png`);
  await closeManager('footer', MANAGER_TRIGGER);
}

// Route with saved Direct credentials: manual form, retention, replacement by code, removal.
async function codeSaved() {
  const secrets = codeSecrets();
  await openManager();
  ok(await manualOpen(), 'A saved Direct route did not open the manual form');
  ok((await value(URL_FIELD)) === ENDPOINT_A, 'The saved endpoint was not shown');
  ok((await value(TOKEN)) === '', 'The saved credential was shown');
  await dialogShows('Leave the token blank to keep your saved credential.');
  await assertNoSecrets(secrets);
  await save(); // Blank token on the same endpoint keeps the credential.
  await savedShows();
  ok(
    await storedIs({ mode: 'direct', remoteUrl: ENDPOINT_A, pairingToken: TOKEN_A }),
    'A blank-token save altered the credential',
  );
  if (browser) {
    const update = await evaluate('window.managedCheckFixture.updates.at(-1)');
    ok(
      !('pairingToken' in update) && !('connectionCode' in update),
      'Retention sent a replacement credential',
    );
  }
  await assertNoSecrets(secrets);

  await showCode(); // Replace the endpoint and credential with a second code.
  ok((await value(CODE)) === '', 'The connection code field was prefilled');
  await pasteCode(CODE_B);
  await previewIs(ENDPOINT_B);
  await assertNoSecrets(secrets, true);
  if (browser) {
    await save();
    await dialogShows(PENDING);
    await dialogShows(ENDPOINT_B);
  } else {
    const start = await saveAndConnect();
    await waitFor(() => socketsTo(ENDPOINT_B, start).length > 0, 'the replacement Direct consumer');
    ok(onlySocketsTo(ENDPOINT_B, start), 'The replacement code fell back to the previous endpoint');
    await openManager();
    await summaryShows('In use', 'Remote Imp credentials', ENDPOINT_B);
    await dialogLacks(PENDING);
  }
  ok(
    await storedIs({ mode: 'direct', remoteUrl: ENDPOINT_B, pairingToken: TOKEN_B }),
    'The replacement code was not saved',
  );
  await assertNoSecrets(secrets);

  await choose('client-location', 'local'); // Cancel keeps; confirmation removes.
  await save();
  await dialogShows('Remove credentials and connect');
  await assertFits();
  await screenshot(`${SHOT}-remove-confirmation.png`);
  await cancel();
  await focusIs(`${DIALOG} button[type="submit"]`, 'Save after cancelling');
  ok(
    await storedIs({ mode: 'direct', remoteUrl: ENDPOINT_B, pairingToken: TOKEN_B }),
    'Cancelling removal changed settings',
  );
  await save();
  if (browser) {
    await click(`${DIALOG} button`, 'Remove credentials and connect');
    await savedShows();
  } else {
    const start = await saveAndConnect('Remove credentials and connect');
    await waitFor(() => socketsTo(LOCAL_STATE, start).length > 0, 'the Local consumer');
    ok(onlySocketsTo(LOCAL_STATE, start), 'Local contacted a removed Direct endpoint');
    await openManager();
    await summaryShows('In use', 'This computer');
  }
  ok(await storedIs({ mode: 'local' }), 'Credentials were not removed');
  await assertNoSecrets(secrets);
  await closeManager('footer', MANAGER_TRIGGER);
}

// Synthetic MUD-client stand-ins on loopback relays for the live-switch phase. Both routes publish
// the same context, so only the route itself can keep their state and actions apart.
const SWITCH_CONTEXT = { session: 'installed_switch', foreground: 1, connection: 1 };
const LOCAL_ACTION = 'ws://127.0.0.1:8787/action';
const within = (promise, description) =>
  Promise.race([
    promise,
    delay(12_000, undefined, { ref: false }).then(() => {
      throw new Error(`Timed out waiting for ${description}`);
    }),
  ]);

class RelayPeer {
  constructor(socket) {
    this.socket = socket;
    this.queue = [];
    this.waiters = [];
    socket.addEventListener('message', ({ data }) => {
      const frame = JSON.parse(String(data));
      const waiter = this.waiters.shift();
      if (waiter) waiter(frame);
      else this.queue.push(frame);
    });
  }

  // The desktop starts its node asynchronously, so a refused connection is retried until it listens.
  static open(url) {
    return waitFor(
      () =>
        new Promise((resolve) => {
          const socket = new WebSocket(url);
          socket.addEventListener('open', () => resolve(new RelayPeer(socket)), { once: true });
          socket.addEventListener('error', () => resolve(null), { once: true });
        }),
      'a synthetic relay connection',
    );
  }

  send(frame) {
    this.socket.send(JSON.stringify(frame));
  }

  next(description) {
    if (this.queue.length) return Promise.resolve(this.queue.shift());
    return within(new Promise((resolve) => this.waiters.push(resolve)), description);
  }

  close() {
    this.socket.close();
  }
}

async function syntheticRoute(port, name, hp) {
  const relay = `ws://127.0.0.1:${port}`;
  const producer = await RelayPeer.open(`${relay}/ingest`);
  const peers = [producer];
  const state = { character: { name, hp: { current: hp, max: 100 }, mana: null, moves: null }, target: null };
  producer.send({
    type: 'select',
    protocol: 2,
    context: SWITCH_CONTEXT,
    state: { character: null, target: null },
  });
  // Identical observations keep the feed fresh without changing the published state.
  const publish = () => producer.send({ type: 'publish', protocol: 2, context: SWITCH_CONTEXT, state });
  publish();
  return {
    name,
    hp,
    publish,
    // One registered consumer serves exactly one dispatch.
    async consumer() {
      const peer = await RelayPeer.open(`${relay}/action-consumer`);
      peers.push(peer);
      peer.send({ type: 'consumer', protocol: 2, context: SWITCH_CONTEXT });
      ok(
        (await peer.next('consumer registration')).type === 'consumer-ready',
        'A synthetic consumer was refused',
      );
      return {
        async dispatch() {
          const frame = await peer.next(`an action on ${name}`);
          ok(
            frame.type === 'dispatch' &&
              frame.command === 'look' &&
              isDeepStrictEqual(frame.context, SWITCH_CONTEXT),
            'An unexpected action reached a synthetic route',
          );
          return frame;
        },
        answer: ({ id }) => peer.send({ type: 'consumer-result', protocol: 2, id, status: 'forwarded' }),
        idle: () => peer.queue.length === 0,
      };
    },
    close() {
      for (const peer of peers) peer.close();
    },
  };
}

const actionFeedback = () =>
  evaluate(`document.querySelector('.action-feedback-region')?.textContent.trim()`);
// Fixed HUD action copy, so a failure can report what the page did without printing it.
const ACTION_COPY = {
  pending: 'Forwarding',
  forwarded: 'Forwarded to the game client',
  'no-context': 'No current MUD game context',
  'context-changed': 'Action was not forwarded because the game context changed',
  'no-consumer': 'Action was not forwarded because the game client action helper',
  rejected: 'Action was not forwarded',
  'timed-out': 'Delivery uncertain. Imp did not retry. Detail: Relay action timed out',
  uncertain: 'Delivery uncertain',
};

// The control's own handler runs in the page: a pointer press computed before the native window
// finishes resizing after a panel closes can land beside a footer action.
const invokeSaved = (label) =>
  waitFor(
    () =>
      evaluate(`(() => {
        const button = [...document.querySelectorAll(${J(`button[aria-label=${J(label)}]`)})].find(
          (candidate) => candidate.getClientRects().length && !candidate.disabled);
        button?.click();
        return !!button;
      })()`),
    `the saved ${label} action`,
  );

async function defineAction(label, command) {
  await click('button[aria-label="Manage actions"]');
  await typeInto('.action-dialog input[type="text"]', label);
  await typeInto('.action-dialog textarea', command);
  await click('.action-dialog button[type="submit"]', 'Save');
  await waitFor(
    () => evaluate(`document.querySelector('.action-dialog .saved-list')?.innerText.includes(${J(label)})`),
    'the saved action',
  );
  await click('button[aria-label="Close action manager"]');
  await waitFor(() => visible(`button[aria-label=${J(label)}]`), 'the saved action control');
}

async function defineAlert(label) {
  await click('button[aria-label="Alerts"]');
  await click('button[aria-label="Manage alerts"]');
  await typeInto('.alert-dialog input[type="text"]', label);
  await click('.alert-dialog button[type="submit"]', 'Add alert');
  await waitFor(
    () => evaluate(`document.querySelector('.alert-dialog')?.innerText.includes(${J(label)})`),
    'the saved alert',
  );
  await click('button[aria-label="Close alert manager"]');
  await click('button[aria-label="Close alerts"]');
}

// Route-independent preferences survive the page replacement that a live switch performs.
async function assertPreferences(action, alert) {
  ok(
    (await evaluate('document.documentElement.dataset.theme')) === 'dark',
    'The theme changed with the route',
  );
  await openSettings();
  ok(
    (await checked('display-mode')) === 'expanded' && (await checked('theme')) === 'dark',
    'Display preferences changed with the route',
  );
  await closeSettings();
  ok(await visible(`button[aria-label=${J(action)}]`), 'The saved action changed with the route');
  await click('button[aria-label="Alerts"]');
  await visibleText(alert);
  await click('button[aria-label="Close alerts"]');
}

// One in-page sequence of real controls keeps the request inside the action's production timeout.
const requestSwitchDuringAction = () =>
  evaluate(`(async () => {
    const frame = () => new Promise((resolve) => requestAnimationFrame(() => resolve()));
    async function find(selector) {
      for (let attempt = 0; attempt < 600; attempt++) {
        const control = [...document.querySelectorAll(selector)].find((candidate) => !candidate.disabled);
        if (control) return control;
        await frame();
      }
      throw new Error('missing control');
    }
    (await find('button[aria-label="Look"]')).click();
    (await find('button[aria-label="Settings"]')).click();
    (await find(${J(MANAGE)})).click();
    (await find(${J(`${DIALOG} input[name="client-location"][value="remote"]`)})).click();
    const advanced = await find(${J(`${DIALOG} details`)});
    if (!advanced.open) advanced.querySelector('summary').click();
    (await find(${J(`${DIALOG} input[name="remote-method"][value="external"]`)})).click();
    (await find(${J(`${DIALOG} button[type="submit"]`)})).click();
    return (await find(${J(`${DIALOG} [role="alert"]`)})).textContent.trim();
  })()`);

async function managedRoundTrip() {
  const { a, b, local } = JSON.parse(readFileSync(join(diagnosticFixture, 'ready.json'), 'utf8'));
  const events = () => readFileSync(join(diagnosticFixture, 'events.log'), 'utf8').split(/\r?\n/);
  const count = (line) => events().filter((event) => event === line).length;
  const traffic = (event, expected = 1) =>
    waitFor(() => count(event) === expected, `fixture evidence: ${event}`);
  let contacted = false;
  const heldPort = createServer((connection) => {
    contacted = true;
    connection.destroy();
  });
  const ports = {
    a: { opens: 0, closes: 0 },
    b: { opens: 0, closes: 0 },
  };
  const label = 'Managed fixture action';
  const action = `button[aria-label=${J(label)}]`;
  const dispatches = (backend) => {
    const prefix = `${backend} ACTION `;
    return events()
      .filter((line) => line.startsWith(prefix))
      .map((line) => JSON.parse(line.slice(prefix.length)));
  };
  const submitAction = async (backend, context) => {
    await traffic(`${backend} CONSUMER READY`);
    await click(action);
    await waitFor(
      async () => (await actionFeedback())?.startsWith(ACTION_COPY.forwarded),
      'the forwarded Managed action',
    );
    const frames = dispatches(backend);
    ok(
      frames.length === 1 && frames[0].command === 'look' && isDeepStrictEqual(frames[0].context, context),
      'Managed forwarded the wrong command or context',
    );
  };
  const chooseManaged = async (target) => {
    await choose('client-location', 'remote');
    await choose('remote-method', 'managed');
    await typeInto(SSH_HOST, target.host);
    await typeInto(SSH_USER, target.username);
    await typeInto(SSH_PORT, String(target.port));
  };
  const assertManaged = async ({ host, username, port }) => {
    await summaryShows('In use', 'Server login', `${username}@${host}:${port}`);
    await dialogLacks(PENDING);
  };
  const connectManaged = async (key, target, submit = saveAndConnect) => {
    const { host, username, port } = target;
    const start = await submit();
    ok(configIs({ mode: 'managed', sshDestination: { host, username, port } }), 'Wrong Managed target saved');
    await traffic(`${key.toUpperCase()} OPEN /state`, ++ports[key].opens);
    await waitFor(() => socketsTo(FORWARD_STATE, start).length > 0, 'the installed Managed consumer');
    ok(onlySocketsTo(FORWARD_STATE, start), 'Managed opened a consumer on another endpoint');
  };
  const retired = (key) => traffic(`${key.toUpperCase()} CLOSED /state`, ++ports[key].closes);

  await openManager((await visible(SETUP_TRIGGER)) ? 'setup' : 'settings');
  await summaryShows('In use', 'No connection configured');
  ok(!existsSync(tunnelConfig) && network.created.length === 0, 'First use already had settings or traffic');
  await chooseManaged(a);
  await screenshot('managed-live-first-setup.png');
  // An occupied port must neither adopt an unrelated listener nor write first-use settings.
  const page = await pageId();
  try {
    await new Promise((resolve, reject) => {
      heldPort.once('error', reject);
      heldPort.listen(8789, '127.0.0.1', resolve);
    });
    await save();
    await dialogShows(PORT_OCCUPIED);
    await summaryShows('In use', 'No connection configured');
    await dialogLacks(PENDING);
    ok(
      !existsSync(tunnelConfig) && (await pageId()) === page,
      'A port conflict committed first-use settings',
    );
    ok(
      heldPort.listening && !contacted && network.created.length === 0,
      'First use contacted the foreign port',
    );
    await screenshot('managed-live-port-occupied.png');
  } finally {
    if (heldPort.listening) await new Promise((resolve) => heldPort.close(resolve));
  }
  await connectManaged('a', a);
  await setView('expanded', 'dark');
  await closeSettings();
  await hudShows(a.name, a.hp);
  await defineAction(label, 'look');
  await submitAction('A', a.context);

  await openManager();
  await assertManaged(a);
  await chooseManaged(b);
  await connectManaged('b', b);
  await retired('a');
  // B accepted the consumer but has not sent its first state. A's context and feedback must be gone.
  await bodyLacks(a.name);
  await bodyLacks(b.name);
  ok((await actionFeedback()) === '', 'The replacement reused action feedback');
  await click(action);
  await waitFor(
    async () => (await actionFeedback())?.startsWith(ACTION_COPY['no-context']),
    'a local action refusal while awaiting fresh Managed state',
  );
  ok(socketsTo('ws://127.0.0.1:8789/action').length === 1, 'An action went out before B supplied context');
  appendFileSync(join(diagnosticFixture, 'commands.log'), 'release b\n');
  await traffic('COMMAND release b');
  await hudShows(b.name, b.hp);
  await submitAction('B', b.context);
  await openManager();
  await assertManaged(b);
  await screenshot('managed-live-target-switch.png');

  await choose('client-location', 'local');
  await saveAndConnect();
  await retired('b');
  ok(configIs({ mode: 'local' }), 'Managed → Local did not save Local');
  await hudShows(local.name, local.hp);
  await openManager();
  await chooseManaged(a);
  await connectManaged('a', a);
  await hudShows(a.name, a.hp);

  // An offline Direct endpoint still becomes the running route, without falling back to Managed.
  await openManager();
  await choose('remote-method', 'direct');
  await showManual();
  await typeInto(URL_FIELD, ENDPOINT_A);
  await typeInto(TOKEN, TOKEN_A);
  const direct = await saveAndConnect();
  await retired('a');
  await waitFor(() => socketsTo(ENDPOINT_A, direct).length > 0, 'the offline Direct consumer');
  ok(onlySocketsTo(ENDPOINT_A, direct), 'Direct fell back to the retired Managed route');
  await openManager();
  await summaryShows('In use', 'Remote Imp credentials', ENDPOINT_A);
  await chooseManaged(b);
  await save();
  await dialogShows('Remove credentials and connect');
  await connectManaged('b', b, () => saveAndConnect('Remove credentials and connect'));
  await hudShows(b.name, b.hp);

  await openManager();
  await chooseExternal();
  await saveAndConnect();
  await retired('b');
  await openManager();
  await summaryShows('In use', 'Own SSH tunnel');
  await chooseManaged(a);
  await connectManaged('a', a);
  await hudShows(a.name, a.hp);
  await openManager();
  await choose('client-location', 'local');
  await saveAndConnect();
  await retired('a');
  await hudShows(local.name, local.hp);
  ok(
    dispatches('A').length === 1 && dispatches('B').length === 1 && dispatches('L').length === 0,
    'Actions were replayed or delivered to another backend',
  );
}

const panelButton = (text) => click(`${SETUP_PANEL} button`, text);
const setupEntry = () => click(`${DIALOG} button`, SETUP_LABEL);
const panelText = () => evaluate(`document.querySelector(${J(SETUP_PANEL)})?.innerText ?? ''`);
const setupShows = (text) =>
  waitFor(async () => (await panelText()).includes(text), `server setup text: ${text}`);
const setupEntryFocused = () => evaluate(`document.activeElement?.textContent.trim() === ${J(SETUP_LABEL)}`);

async function setupKey(text, key = 'Enter') {
  await syncBrowserViewport();
  const focused = () =>
    evaluate(
      `document.activeElement?.textContent.trim() === ${J(text)} ||
     document.activeElement?.labels?.[0]?.textContent.trim() === ${J(text)}`,
    );
  for (let step = 0; step < 40 && !(await focused()); step++) await press('Tab');
  ok(await focused(), `Tab did not reach ${text}`);
  ok(
    await evaluate(`(() => {
    const element = document.activeElement;
    const box = element.getBoundingClientRect();
    return element.matches(':focus-visible') &&
      element.contains(document.elementFromPoint(box.x + box.width / 2, box.y + box.height / 2));
  })()`),
    `Keyboard focus on ${text} was clipped or hidden`,
  );
  await press(key);
}

async function browserServerSetup() {
  const bridge = (expression) => evaluate(`window.serverSetupFixture.${expression}`);
  const managed = (expression) => evaluate(`window.managedCheckFixture.${expression}`);
  const destination = { sshTarget: 'imp-browser-fixture' };
  let operation = 0;
  let requestId = 0;
  const pending = async (command) => {
    operation++;
    await waitFor(async () => (await bridge('requests.length')) === operation, `the setup ${command} IPC`);
    const request = await bridge('requests.at(-1)');
    ok(request.command === command, 'The wrong setup operation crossed IPC');
    ok(
      Number.isSafeInteger(request.args.requestId) && request.args.requestId > requestId,
      'Setup did not allocate a new Managed request ID',
    );
    requestId = request.args.requestId;
    ok(isDeepStrictEqual(request.args.destination, destination), 'Setup changed the selected destination');
    return request.args;
  };
  const finish = (result) => bridge(`requests.at(-1).resolve(${J(result)})`);
  const reply = (verdict, overrides) =>
    finish({ result: 'server', report: serverReport(verdict, overrides) });
  const probe = async (again = false) => {
    await panelButton(again ? 'Check again' : 'Check this server');
    await pending('probe_managed_server');
  };
  const shot = (name) => screenshot(`${name}.png`);
  const scoped = (selector) => `${SETUP_PANEL} ${selector}`;
  const scrollTo = (selector, block = 'start') =>
    evaluate(`document.querySelector(${J(scoped(selector))}).scrollIntoView({block: ${J(block)}})`);
  const labels = (selector) =>
    evaluate(`[...document.querySelectorAll(${J(scoped(selector))})]
    .map(input => input.labels[0].textContent.trim())`);

  await hudShows('Browser Active Fixture', 67);
  await setView('compact', 'light');
  await openManager();
  await shot('01-compact-light-entry');
  await setupKey(SETUP_LABEL);
  await setupShows('Check this server');
  await shot('02-compact-light-read-only');
  ok((await bridge('requests.length')) === 0, 'Opening setup contacted the server without an action');
  await setupKey('Check this server');
  await pending('probe_managed_server');
  await shot('03-compact-light-probing');
  await reply('eligible', { warnings: ['low_disk'] });
  await setupShows('Imp can be set up here.');
  await shot('04-compact-light-eligible-low-disk');
  await scrollTo('.confirmations', 'center');
  const confirmations = await labels('input[type="checkbox"]');
  ok(confirmations.length === 6, 'Setup did not show six separate TinyFugue confirmations');
  await shot('05-compact-light-six-confirmations');
  for (const label of confirmations) await setupKey(label, ' ');
  const startup = scoped('input[type="radio"]');
  await waitFor(() => visible(startup), 'the startup file choices');
  ok(
    await evaluate(`![...document.querySelectorAll(${J(startup)})].some(input => input.checked)`),
    'Setup selected a startup file without the player',
  );
  await scrollTo('fieldset', 'end');
  await shot('06-compact-light-startup-unselected');
  await click(scoped('fieldset > label:last-of-type input[type="radio"]'));
  const path = scoped('.path-field :is(input, textarea)');
  await typeInto(path, 'relative-file');
  ok(
    await evaluate(`document.querySelector(${J(path)})?.getAttribute('aria-invalid') === 'true'`),
    'A relative startup path was not marked invalid',
  );
  await shot('07-compact-light-custom-startup');
  const chosenPath = '/home/fixture/client-profiles/tinyfugue/playing.tfrc';
  await typeInto(path, chosenPath);
  await scrollTo('details:has(.approval)');
  await shot('08-compact-light-review');
  const approval = (await labels('input[type="checkbox"]')).find((label) => label.startsWith('I approve'));
  ok(
    approval && approval.includes(destination.sshTarget) && approval.includes(chosenPath),
    'Consent did not identify both the exact destination and startup file',
  );
  const installActions = '.approval + .actions';
  await scrollTo(installActions, 'end');
  ok(
    await evaluate(`document.querySelector(${J(scoped(`${installActions} button`))}).disabled`),
    'Install was enabled without a separate approval',
  );
  await shot('08b-compact-light-awaiting-consent');
  ok(
    (await bridge('requests.length')) === operation,
    'Entering a startup path started installation without consent',
  );
  await setupKey(approval, ' ');
  await scrollTo(installActions, 'end');
  await shot('09-compact-light-consented');
  await setupKey('Install on server');
  const install = await pending('install_managed_server');
  ok(install.startupFile === chosenPath, 'Installation changed the approved startup path');
  await setupShows('Stop waiting');
  await shot('10-compact-light-installing');
  await setupKey('Stop waiting');
  await waitFor(
    async () => (await managed('cancellations.at(-1)?.requestId')) === install.requestId,
    'Stop waiting to cancel only the identified local install request',
  );
  await shot('11-compact-light-stop-waiting');
  await finish({ result: 'stopped' });
  await pending('probe_managed_server');
  await shot('12-compact-light-reconciling');
  const incomplete = {
    transaction: 'not_completed',
    mutation: 'unknown',
    rollback: 'unknown',
    capture: 'unknown',
    historicalVerification: 'not_reached',
    services: 'not_reached',
    health: 'not_reached',
    historyBinding: 'unknown',
    currentVerification: 'not_verified',
    discrepancy: 'unknown',
  };
  await reply('install_in_progress', {
    lock: 'held',
    lastAttempt: setupAttempt({
      ...incomplete,
      state: 'running',
      phase: 'install',
      reportQuality: 'not_reached',
    }),
  });
  await setupShows('An Imp installation is running on this server.');
  await shot('13-compact-light-running-install');
  await probe(true);
  const installed = { installation: matchingServer, lastAttempt: setupAttempt() };
  await reply('existing_installation', installed);
  await setupShows('Continue');
  await shot('14-compact-light-reconciled');
  ok(!(await panelText()).includes('Install on server'), 'Reconciliation offered another mutating operation');
  ok(
    (await bridge('requests.filter(request => request.command === "install_managed_server").length')) === 1,
    'Stop or reconciliation started another install',
  );
  await panelButton('Back');
  await waitFor(setupEntryFocused, 'Back to restore focus to the setup entry');
  await closeManager('escape', MANAGER_TRIGGER);
  for (const [layout, theme] of [
    ['compact', 'dark'],
    ['expanded', 'light'],
  ]) {
    await setView(layout, theme);
    await openManager();
    await setupEntry();
    await setupShows('Check this server');
    await shot(`14-${layout}-${theme}-read-only`);
    await closeManager('escape', MANAGER_TRIGGER);
  }

  await setView('expanded', 'dark');
  await openManager();
  await shot('15-expanded-dark-entry');
  await setupEntry();
  await probe();
  for (const [file, verdict, overrides] of [
    ['16-expanded-dark-matching', 'existing_installation', { installation: matchingServer }],
    [
      '17-expanded-dark-mismatch',
      'existing_installation',
      { installation: { ...matchingServer, version: '1.0.0' } },
    ],
    [
      '18-expanded-dark-direct',
      'existing_installation',
      { installation: { ...matchingServer, direct: 'yes' } },
    ],
    ['19-expanded-dark-unsafe-paths', 'unsafe_paths', { lock: 'unsafe' }],
    [
      '20-expanded-dark-indeterminate',
      'indeterminate',
      {
        installation: {
          state: 'unknown',
          version: 'invalid',
          direct: 'unknown',
          relay: 'unknown',
          feed: 'unknown',
          health: 'unchecked',
        },
      },
    ],
    [
      '21-expanded-dark-needs-recovery',
      'needs_recovery',
      {
        lastAttempt: setupAttempt({
          ...incomplete,
          state: 'unresolved',
          phase: 'install',
          reportQuality: 'missing',
        }),
      },
    ],
    [
      '22-expanded-dark-missing-prerequisites',
      'missing_prerequisites',
      { missing: ['curl', 'user_manager'] },
    ],
    ['23-expanded-dark-platform', 'unsupported_platform', {}],
    ['24-expanded-dark-account', 'unsupported_account', {}],
    [
      '25-expanded-dark-capture-present',
      'existing_installation',
      {
        ...installed,
        lastAttempt: setupAttempt({ capture: 'present' }),
      },
    ],
    [
      '26-expanded-dark-capture-manual',
      'existing_installation',
      {
        ...installed,
        lastAttempt: setupAttempt({ capture: 'review_required' }),
      },
    ],
    [
      '27-expanded-dark-capture-unknown',
      'existing_installation',
      {
        ...installed,
        lastAttempt: setupAttempt({ capture: 'unknown', reportQuality: 'missing' }),
      },
    ],
    [
      '28-expanded-dark-unverified',
      'needs_recovery',
      {
        ...installed,
        lastAttempt: setupAttempt({
          state: 'installed_unverified',
          historicalVerification: 'no',
          currentVerification: 'not_verified',
        }),
      },
    ],
    [
      '29-expanded-dark-services',
      'existing_installation',
      {
        installation: { ...matchingServer, feed: 'inactive', health: 'failed' },
        lastAttempt: setupAttempt({ services: 'inactive', health: 'failed' }),
        warnings: ['linger_off'],
      },
    ],
  ]) {
    await reply(verdict, overrides);
    await setupShows('What Imp found');
    ok(
      !(await panelText()).includes('Install on server'),
      'A blocked or existing server offered installation',
    );
    await shot(file);
    if (file !== '29-expanded-dark-services') await probe(true);
  }
  for (const [file, overrides] of [
    ['30-expanded-dark-install-capture-present', { capture: 'present' }],
    ['31-expanded-dark-install-capture-manual', { capture: 'review_required' }],
    [
      '32-expanded-dark-install-capture-unknown',
      {
        capture: 'unknown',
        reportQuality: 'missing',
        historyBinding: 'unknown',
        discrepancy: 'unknown',
      },
    ],
    [
      '33-expanded-dark-install-unverified',
      {
        state: 'installed_unverified',
        reason: 'post_verify_failed',
        historicalVerification: 'no',
        currentVerification: 'not_verified',
      },
    ],
    ['34-expanded-dark-install-capture-inserted', {}],
  ]) {
    await panelButton('Back');
    await waitFor(setupEntryFocused, 'Back to restored Managed entry');
    await setupEntry();
    await probe();
    await reply('eligible', { tfrc: 'absent' });
    await setupShows('Imp can be set up here.');
    ok(
      (await labels('input[type="radio"]')).length === 0,
      'Startup selection preceded TinyFugue confirmations',
    );
    for (let index = 1; index <= 6; index++) {
      await click(scoped(`.confirmations > div:nth-child(${index}) input`));
    }
    await click(scoped('fieldset > label:first-of-type input[type="radio"]'));
    await click(scoped('.approval input'));
    await panelButton('Install on server');
    const request = await pending('install_managed_server');
    ok(request.startupFile === '~/tfrc', 'Absent ~/.tfrc was still offered as a startup file');
    const attempt = setupAttempt({ manuallyResolved: false, currentVerification: 'verified', ...overrides });
    const verdict = attempt.state === 'installed' ? 'existing_installation' : 'needs_recovery';
    await finish({
      result: 'attempt',
      report: serverReport(verdict, { installation: matchingServer, lastAttempt: attempt }),
      attempt,
    });
    await setupShows('What Imp found');
    await shot(file);
  }
  await setupShows('Continue');
  await setupKey('Setup progress');
  const stages = await evaluate(`[...document.querySelectorAll(${J(scoped('.evidence ol > li'))})]
    .map(item => item.innerText)`);
  ok(
    stages.length === 9 &&
      stages[3].endsWith('Confirmed') &&
      stages[4].endsWith('Confirmed in installer report') &&
      stages[6].endsWith('Not checked here') &&
      stages[7].endsWith('Not applied by setup') &&
      stages[8].endsWith('Your confirmation needed'),
    'Setup conflated current verification, capture, Check, Save, or live gameplay',
  );
  await scrollTo('.evidence ol', 'center');
  await shot('35-expanded-dark-nine-stages');
  await scrollTo('.evidence + .actions', 'end');
  await shot('35b-expanded-dark-continue');
  await setupKey('Continue');
  await syncBrowserViewport();
  await waitFor(async () => !(await visible(SETUP_PANEL)), 'Continue to return to the Managed form');
  await focusIs(CHECK, 'Check connection after Continue');
  await checkShows(CHECK_COPY.progress);
  const checkArgs = await managed('checks.at(-1)?.args');
  ok(
    checkArgs?.requestId > requestId && isDeepStrictEqual(checkArgs.destination, destination),
    'Continue did not issue a new Managed Check for the same server',
  );
  ok((await managed('saves')) === 0, 'Continue saved or connected without explicit consent');
  await managed(`checks.at(-1).resolve('down')`);
  await checkShows('Imp is reachable through SSH; waiting for TinyFugue.');
  await shot('36-expanded-dark-managed-check');
  await save();
  await waitFor(async () => (await managed('saves')) === 1, 'explicit Save and connect');
  ok(
    (await bridge('requests.filter(request => request.command === "install_managed_server").length')) === 6,
    'Continue or Save started another install',
  );
  await assertNoSecrets(['a'.repeat(64)]);
}

async function installedServerSetup() {
  const before = rawConfig();
  const live = await liveSocketsTo(LOCAL_STATE);
  for (const [layout, theme] of [
    ['compact', 'light'],
    ['expanded', 'dark'],
  ]) {
    await setView(layout, theme);
    await openManager();
    await choose('client-location', 'remote');
    await choose('remote-method', 'managed');
    await typeInto(SSH_HOST, DESTINATION.host);
    await typeInto(SSH_USER, DESTINATION.username);
    await typeInto(SSH_PORT, String(DESTINATION.port));
    await setupKey(SETUP_LABEL);
    await setupShows('Check this server');
    await screenshot(`installed-server-setup-${layout}-read-only.png`);
    await setupKey('Check this server');
    await setupShows('Check again');
    await setupShows('SSH could not reach the server.');
    ok(!(await panelText()).includes('Install on server'), 'Blocked loopback offered a native install');
    await screenshot(`installed-server-setup-${layout}-blocked.png`);
    await setupKey('Back');
    await waitFor(setupEntryFocused, 'installed setup Back to restore launcher focus');
    ok(
      (await value(SSH_HOST)) === DESTINATION.host &&
        (await value(SSH_USER)) === DESTINATION.username &&
        (await value(SSH_PORT)) === String(DESTINATION.port),
      'Installed setup did not preserve the draft',
    );
    await closeManager('escape', MANAGER_TRIGGER);
  }
  ok(
    bytesAre(before) && live.every((id) => !network.closed.has(id)),
    'Read-only setup changed the running connection',
  );
}

const phases = {
  'browser-server-setup': browserServerSetup,
  'server-setup-ui': installedServerSetup,
  async 'server-setup-capability'() {
    const option = process.argv.indexOf('--server-archive-manifest');
    ok(option >= 0, 'Missing the candidate server archive manifest');
    const manifest = readFileSync(process.argv[option + 1], 'utf8');
    const version = /^IMP_SERVER_VERSION=([0-9]+\.[0-9]+\.[0-9]+)\r?$/m.exec(manifest)?.[1];
    const digest = /^IMP_SERVER_ARCHIVE_SHA256=([a-f0-9]{64})\r?$/m.exec(manifest)?.[1];
    ok(version && digest, 'Candidate server archive manifest is invalid');
    await waitFor(
      () => evaluate('typeof window.__TAURI_INTERNALS__?.invoke === "function"'),
      'the installed native invoke bridge',
    );
    const capability = await evaluate('window.__TAURI_INTERNALS__.invoke("server_setup_capability")');
    ok(
      capability?.available === true &&
        capability.version === version &&
        capability.source === 'preseeded' &&
        capability.archiveSha256 === digest,
      'Installed desktop capability does not match the candidate server archive',
    );
  },
  async first() {
    await openManager('setup');
    await dialogShows('No connection configured');
    await dialogLacks(PENDING);
    // No route is preselected, so nothing can be saved by accident.
    ok((await checked('client-location')) === null, 'A client location was preselected');
    ok(!(await visible(`${DIALOG} input[name="remote-method"]`)), 'Remote methods shown before a choice');
    ok(!(await visible(CHECK)), 'An unset route offered a Managed check');
    ok(await saveDisabled(), 'Save was enabled with no route chosen');
    await focusIs(`${DIALOG} input[name="client-location"][value="local"]`, 'first location choice');
    await press(' '); // Keyboard selection of the focused radio.
    await waitFor(async () => (await checked('client-location')) === 'local', 'keyboard selection');
    await noFields();
    ok(!(await visible(CHECK)), 'Local offered a Managed check');
    await choose('client-location', 'remote');
    ok((await checked('remote-method')) === null, 'A remote method was preselected');
    ok(await saveDisabled(), 'Save was enabled with no remote method chosen');
    await noFields();
    ok(!(await evaluate(`document.querySelector(${J(`${DIALOG} details`)}).open`)), 'Advanced started open');

    await choose('remote-method', 'managed');
    await click(SSH_HOST);
    await press('Enter');
    await assertInvalid('Enter a server hostname or IP address.', SSH_HOST);
    await click(SSH_ENTRY, 'Use an existing SSH alias');
    await click(SSH);
    await press('Enter');
    await assertInvalid('Enter your SSH target.', SSH);
    await typeInto(SSH, 'imp-fixture');
    await click(SSH_ENTRY, 'Use server and username');
    await waitFor(() => visible(SSH_HOST), 'the server address field');
    await choose('remote-method', 'direct');
    ok(!(await visible(CHECK)), 'Direct offered a Managed check');
    ok(
      (await visible(CODE)) && !(await visible(URL_FIELD)) && !(await visible(TOKEN)),
      'Direct did not start with the connection code',
    );
    await showManual();
    ok((await value(URL_FIELD)) === '' && (await value(TOKEN)) === '', 'Direct fields were prefilled');
    await typeInto(URL_FIELD, 'https://127.0.0.1/state');
    await press('Enter');
    await assertInvalid('Enter a WSS state URL ending in /state', URL_FIELD);
    await typeInto(URL_FIELD, 'wss://127.0.0.1/state');
    await press('Enter');
    await assertInvalid('Enter the pairing token for this endpoint.', TOKEN);
    await typeInto(TOKEN, 'short');
    await press('Enter');
    await assertInvalid('Enter a valid 43-character pairing token', TOKEN);
    await typeInto(TOKEN, '');
    await chooseExternal();
    ok((await checked('remote-method')) === 'external', 'External could not be chosen');
    await click(`${DIALOG} summary`, 'Advanced'); // Collapsing Advanced withdraws External.
    await waitFor(saveDisabled, 'Save to be disabled after collapsing Advanced');
    ok((await checked('remote-method')) === null, 'External stayed selected after collapsing Advanced');
    await tabWrap();
    await closeManager('footer', SETUP_TRIGGER);
    ok(!existsSync(tunnelConfig), 'Exploring the manager wrote settings');

    await click('button', 'Not now');
    await visibleText(DEFERRED_HINT);
    await eachView(async () => {
      await dialogShows('No connection configured');
      ok((await checked('client-location')) === null, 'A client location was preselected');
      await choose('client-location', 'remote');
      await choose('remote-method', 'direct');
      await showManual();
      await assertFits();
      await typeInto(URL_FIELD, 'wss://127.0.0.1/state');
      await save();
      await assertInvalid('Enter the pairing token for this endpoint.', TOKEN);
      ok(!existsSync(tunnelConfig), 'A rejected draft wrote settings');
    });
  },

  async deferred() {
    await visibleText(DEFERRED_HINT); // Dismissal persisted.
    ok(!existsSync(tunnelConfig), 'Deferral wrote settings');
    await openManager();
    await dialogShows('No connection configured');
    await choose('client-location', 'local');
    await noFields(); // Local needs no endpoint or credential.
    ok(!(await saveDisabled()), 'Local could not be saved');
    ok(network.created.length === 0, 'An unconfigured desktop attempted a consumer or action connection');
    // First setup connects in this desktop process: the replacement page consumes the desktop node.
    const before = await saveAndConnect();
    ok(configIs({ mode: 'local' }), 'Local was not saved');
    await waitFor(() => socketsTo(LOCAL_STATE, before).length > 0, 'the Local consumer');
    ok(onlySocketsTo(LOCAL_STATE, before), 'First setup contacted another endpoint');
    ok(!(await visible(SETUP_TRIGGER)), 'The connected desktop still offered first-use setup');
    await openManager();
    await summaryShows('In use', 'This computer');
    await dialogLacks(PENDING);
    ok((await checked('client-location')) === 'local', 'Running Local was not selected');
    await assertNoSecrets();
    await screenshot('installed-first-setup-connected.png');
    await closeManager('footer', MANAGER_TRIGGER);
  },

  async local() {
    await eachView(async () => {
      await dialogShows('This computer');
      await dialogShows('In use');
      await dialogLacks(PENDING);
      ok((await checked('client-location')) === 'local', 'Running Local was not selected');
      await noFields();
    });
    await openManager();
    const page = await pageId();
    const running = network.created.length;
    await save(); // Unchanged: nothing pauses or reloads.
    await dialogShows(SAVED);
    await dialogLacks(PENDING);
    ok(configIs({ mode: 'local' }), 'An unchanged save altered settings');
    ok(
      (await pageId()) === page && network.created.length === running,
      'An unchanged save replaced the consumer',
    );
    await chooseExternal(); // Mode change, applied live.
    const local = socketsTo(LOCAL_STATE).map(({ id }) => id);
    const before = await saveAndConnect();
    ok(config().mode === 'external', 'External was not saved');
    await waitFor(() => socketsTo(FORWARD_STATE, before).length > 0, 'the External consumer');
    await waitFor(() => local.every((id) => network.closed.has(id)), 'the Local consumer to close');
    ok(onlySocketsTo(FORWARD_STATE, before), 'The External page contacted the Local endpoint');
    await openManager();
    await summaryShows('In use', 'Own SSH tunnel');
    await dialogLacks(PENDING);
    await closeManager('escape', MANAGER_TRIGGER);
  },

  async managed() {
    const seeded = config();
    const alternate = seeded.sshTarget.replace('imp-fixture@', 'imp-alternate@');
    ok(alternate !== seeded.sshTarget, 'The Managed fixture has an unexpected target');
    await eachView(async () => {
      await dialogShows('Server login');
      await dialogShows(seeded.sshTarget);
      ok((await checked('remote-method')) === 'managed', 'Managed was not selected');
      ok((await value(SSH)) === seeded.sshTarget, 'The saved target was not shown');
      await typeInto(SSH, '');
      await save();
      await assertInvalid('Enter your SSH target.', SSH);
      ok(configIs(seeded), 'A rejected target changed settings');
    });
    await openManager();
    await screenshot('managed-ssh-alias.png');
    const adopted = await liveSocketsTo(FORWARD_STATE);
    const page = await pageId();
    const running = network.created.length;
    await save(); // Unchanged.
    await dialogShows(SAVED);
    await dialogLacks(PENDING);
    ok(configIs(seeded), 'An unchanged save altered settings');
    ok(
      network.created.length === running && adopted.every((id) => !network.closed.has(id)),
      'An equivalent Managed save interrupted the adopted consumer',
    );
    const before = rawConfig();
    await typeInto(SSH, alternate);
    await click(`${DIALOG} button[type="submit"]`, 'Save and connect');
    await dialogShows(PORT_OCCUPIED);
    await summaryShows('In use', 'Server login', seeded.sshTarget);
    await dialogLacks(PENDING);
    ok(bytesAre(before), 'An occupied port changed the saved alias');
    ok((await pageId()) === page, 'A refused Managed save replaced the page');
    await waitFor(() => adopted.every((id) => network.closed.has(id)), 'the suspended consumer to close');
    const resumed = await liveSocketsTo(FORWARD_STATE);
    ok(
      resumed.length === 1 && !adopted.includes(resumed[0]) && onlySocketsTo(FORWARD_STATE, running),
      'A refused Managed save did not resume only the adopted route',
    );
    // Switching away from an adopted forward retires Imp's consumer, not the independent relay.
    await choose('client-location', 'local');
    const start = await saveAndConnect();
    await waitFor(() => resumed.every((id) => network.closed.has(id)), 'the adopted consumer to close');
    await waitFor(() => socketsTo(LOCAL_STATE, start).length > 0, 'the Local consumer');
    ok(configIs({ mode: 'local' }), 'Leaving the adopted connection did not save Local');
  },

  async 'managed-structured'() {
    const before = rawConfig();
    await openManager();
    await choose('client-location', 'remote');
    await choose('remote-method', 'managed');
    await typeInto(SSH_HOST, DESTINATION.host);
    await typeInto(SSH_USER, DESTINATION.username);
    await typeInto(SSH_PORT, String(DESTINATION.port));
    await closeManager('escape', MANAGER_TRIGGER);
    ok(bytesAre(before), 'Closing an unsaved server login changed settings');

    await openManager();
    await summaryShows('In use', 'This computer');
    await dialogLacks(PENDING);
    ok((await checked('client-location')) === 'local', 'The cancelled server login was retained');
    await choose('client-location', 'remote');
    await choose('remote-method', 'managed');
    await typeInto(SSH_HOST, DESTINATION.host);
    await save();
    await assertInvalid('Enter a valid SSH username.', SSH_USER);
    await typeInto(SSH_USER, DESTINATION.username);
    await typeInto(SSH_PORT, '0');
    await save();
    await assertInvalid('Enter a port from 1 to 65535.', SSH_PORT);
    ok(bytesAre(before), 'Rejected server login settings changed the file');
    await typeInto(SSH_PORT, String(DESTINATION.port));
    const page = await pageId();
    const running = await liveSocketsTo(LOCAL_STATE);
    const saving = network.created.length;
    await click(`${DIALOG} button[type="submit"]`, 'Save and connect');
    await dialogShows(PORT_OCCUPIED);
    await summaryShows('In use', 'This computer');
    await dialogLacks(PENDING);
    ok(bytesAre(before), 'A port conflict changed the saved Local route');
    ok((await pageId()) === page, 'A refused Managed save replaced the page');
    await waitFor(
      () => running.every((id) => network.closed.has(id)),
      'the suspended Local consumer to close',
    );
    const resumed = await liveSocketsTo(LOCAL_STATE);
    ok(
      resumed.length === 1 && !running.includes(resumed[0]) && onlySocketsTo(LOCAL_STATE, saving),
      'A refused Managed save did not resume only the Local route',
    );
    await closeManager('footer', MANAGER_TRIGGER);
  },

  async 'managed-restart'() {
    const before = rawConfig();
    ok(
      configIs({ mode: 'managed', sshDestination: DESTINATION }),
      'The saved server login did not survive restart',
    );
    await liveSocketsTo(FORWARD_STATE);
    const check = async () => {
      await summaryShows('In use', 'Server login', DESTINATION_LABEL);
      await dialogLacks(PENDING);
      ok((await checked('remote-method')) === 'managed', 'Managed was not selected after restart');
      ok((await value(SSH_HOST)) === DESTINATION.host, 'The saved server was not shown');
      ok((await value(SSH_USER)) === DESTINATION.username, 'The saved username was not shown');
      ok((await value(SSH_PORT)) === String(DESTINATION.port), 'The saved port was not shown');
      ok(!(await visible(SSH)), 'The alias field was shown for a structured server login');
    };
    await eachView(check);
    await openManager();
    await check();
    await screenshot('managed-ssh-server-login.png');
    await closeManager('footer', MANAGER_TRIGGER);
    ok(bytesAre(before), 'Opening a saved server login rewrote it');
  },

  async external() {
    await eachView(async () => {
      await dialogShows('Own SSH tunnel');
      await dialogLacks(PENDING);
      ok((await checked('client-location')) === 'remote', 'Remote was not selected');
      ok((await checked('remote-method')) === 'external', 'External was not selected');
      ok(!(await visible(CHECK)), 'External offered a Managed check');
      ok(await evaluate(`document.querySelector(${J(`${DIALOG} details`)}).open`), 'Advanced was closed');
      await noFields();
    });
  },

  async direct() {
    const seeded = config();
    const moved = new URL(seeded.remoteUrl);
    moved.pathname = '/alternate/state'; // Same reserved socket, different path.
    const alternate = moved.href;
    const secrets = [seeded.pairingToken, TOKEN_A, TOKEN_B];
    await eachView(async () => {
      await dialogShows('Remote Imp credentials');
      ok((await checked('remote-method')) === 'direct', 'Direct was not selected');
      ok((await value(URL_FIELD)) === seeded.remoteUrl, 'The saved endpoint was not shown');
      ok((await value(TOKEN)) === '', 'The saved credential was shown');
      await dialogShows('Leave the token blank to keep your saved credential.');
      await assertNoSecrets(secrets);
      await choose('client-location', 'local'); // Removal needs confirmation.
      await save();
      await dialogShows('Remove credentials and connect');
      await assertFits();
      await cancel();
      await focusIs(`${DIALOG} button[type="submit"]`, 'Save after cancelling');
      ok(configIs(seeded), 'Cancelling removal changed settings');
    });
    await openManager();
    const page = await pageId();
    await save(); // Blank token on the same endpoint keeps the credential and the route.
    await dialogShows(SAVED);
    await dialogLacks(PENDING);
    ok(configIs(seeded), 'A blank-token save altered the credential');
    ok((await pageId()) === page, 'An unchanged Direct save replaced the page');
    await assertNoSecrets(secrets);

    await typeInto(TOKEN, TOKEN_A); // Token-only change: a different route, applied live.
    await assertNoSecrets(secrets, true);
    let before = await saveAndConnect();
    ok(configIs({ ...seeded, pairingToken: TOKEN_A }), 'The token was not replaced');
    await waitFor(() => socketsTo(seeded.remoteUrl, before).length > 0, 'the replacement-token consumer');
    ok(onlySocketsTo(seeded.remoteUrl, before), 'The replacement-token page contacted another endpoint');
    await openManager();
    await summaryShows('In use', 'Remote Imp credentials', seeded.remoteUrl);
    await dialogLacks(PENDING);
    await assertNoSecrets(secrets);

    // A changed endpoint is bound to a new token; without one the save is rejected untouched.
    await typeInto(URL_FIELD, alternate);
    await dialogShows('Enter the pairing token for this endpoint.');
    const bytes = rawConfig();
    await save();
    await assertInvalid('Enter the pairing token for this endpoint.', TOKEN);
    ok(bytesAre(bytes), 'A rejected endpoint change altered settings');
    await typeInto(TOKEN, TOKEN_B); // Endpoint change, applied live with no fallback to the old endpoint.
    before = await saveAndConnect();
    ok(
      configIs({ mode: 'direct', remoteUrl: alternate, pairingToken: TOKEN_B }),
      'The endpoint was not saved',
    );
    await waitFor(() => socketsTo(alternate, before).length > 0, 'the replacement endpoint consumer');
    ok(onlySocketsTo(alternate, before), 'The replacement endpoint page fell back to the old endpoint');
    await openManager();
    await summaryShows('In use', 'Remote Imp credentials', alternate);
    await dialogLacks(PENDING);
    await assertNoSecrets(secrets);

    await choose('client-location', 'local'); // Mode change; cancel keeps, confirm removes.
    await save();
    await cancel();
    await focusIs(`${DIALOG} button[type="submit"]`, 'Save after cancelling');
    ok(
      configIs({ mode: 'direct', remoteUrl: alternate, pairingToken: TOKEN_B }),
      'Cancelling removal changed settings',
    );
    await save();
    before = await saveAndConnect('Remove credentials and connect');
    const removed = config();
    ok(
      removed.mode === 'local' && !removed.pairingToken && !removed.remoteUrl,
      'Credentials were not removed',
    );
    await waitFor(() => socketsTo(LOCAL_STATE, before).length > 0, 'the Local consumer');
    ok(onlySocketsTo(LOCAL_STATE, before), 'Local contacted a removed Direct endpoint');
    await openManager();
    await summaryShows('In use', 'This computer');
    await dialogLacks(PENDING);
    await assertNoSecrets(secrets);
    await closeManager('footer', MANAGER_TRIGGER);
  },

  async legacy() {
    // A legacy empty file is an existing External route, not first use.
    const before = rawConfig();
    await bodyLacks('Connection not set up');
    ok(!(await visible(SETUP_TRIGGER)), 'A first-use prompt was offered for an existing route');
    await eachView(async () => {
      await dialogShows('Own SSH tunnel');
      await dialogLacks('No connection configured');
      await dialogLacks(PENDING);
      ok((await checked('remote-method')) === 'external', 'External was not selected');
      await noFields();
    });
    ok(bytesAre(before), 'Opening a legacy file rewrote it');
  },

  async invalid() {
    await bodyLacks('Connection not set up');
    const before = rawConfig();
    await visibleText('Connection settings unavailable');
    await openManager('setup');
    await dialogShows('Imp could not read tunnel.json');
    await dialogLacks('Where does your MUD client run?');
    ok(!(await visible(`${DIALOG} :is(input, button[type="submit"])`)), 'Unreadable settings offer controls');
    await closeManager('escape', SETUP_TRIGGER);
    await eachView(async () => {
      await dialogShows('Imp could not read tunnel.json');
      ok(
        !(await visible(`${DIALOG} :is(input, button[type="submit"])`)),
        'Unreadable settings offer controls',
      );
    });
    ok(bytesAre(before), 'Unreadable settings were overwritten');
  },

  'managed-diagnostic': installedManagedDiagnostic,
  'managed-round-trip': managedRoundTrip,
  'browser-managed': browserManaged,

  async code() {
    await setView('expanded', 'dark');
    await codeNew();
    await closeSettings();
  },

  // Relaunched by the harness: the saved code must have become the running Direct route.
  async 'code-restart'() {
    await setView('compact', 'light');
    await openManager();
    await dialogShows('Remote Imp credentials');
    await dialogLacks(PENDING);
    await closeManager('footer', MANAGER_TRIGGER);
    await codeSaved();
    await closeSettings();
  },

  async 'browser-direct'() {
    await hudShows('Browser Active Fixture', 67);
    await setView('expanded', 'dark');
    await codeNew();
    await setView('compact', 'light');
    await codeSaved();
    await closeSettings();
    await hudShows('Browser Active Fixture', 67);
    ok(
      await evaluate(`(() => {
        const { sockets, closed, saves } = window.managedCheckFixture;
        return sockets.length === 1 + saves && closed.length === saves &&
          [...sockets, ...closed].every((path) => path === '/state');
      })()`),
      'A browser save failed to restore only the intact fixture consumer',
    );
  },

  // Live replacement between the desktop node and a running external endpoint in one desktop process.
  async switch() {
    const local = await syntheticRoute(8787, 'LocalSwitchFixture', 72);
    const external = await syntheticRoute(8789, 'ExternalSwitchFixture', 61);
    const alert = 'Switch fixture alert';
    try {
      await setView('expanded', 'dark');
      await closeSettings();
      local.publish();
      await hudShows(local.name, local.hp);
      await defineAction('Look', 'look');
      await defineAlert(alert);

      let served = await local.consumer();
      await invokeSaved('Look');
      served.answer(await served.dispatch());
      await waitFor(
        async () => (await actionFeedback())?.startsWith('Forwarded'),
        'the forwarded Local action',
      );

      // While an action is in flight, Save and connect writes nothing and pauses nothing.
      const held = await local.consumer();
      const page = await pageId();
      const localStates = await liveSocketsTo(LOCAL_STATE);
      const requested = network.created.length;
      const refusal = await requestSwitchDuringAction();
      ok(
        refusal === 'Wait for the current action to finish, then save again.',
        'A save was admitted during an action',
      );
      const pending = await held.dispatch();
      ok(configIs({ mode: 'local' }), 'A refused save wrote settings');
      ok((await pageId()) === page, 'A refused save replaced the page');
      ok(
        localStates.every((id) => !network.closed.has(id)) && socketsTo(LOCAL_STATE, requested).length === 0,
        'A refused save paused the consumer',
      );
      held.answer(pending);
      await waitFor(
        () => socketsTo(LOCAL_ACTION).every(({ id }) => network.closed.has(id)),
        'the held action to settle',
      );

      // The dialog still requests External: the Local consumer retires before the replacement page boots.
      let before = await saveAndConnect();
      ok(config().mode === 'external', 'External was not saved');
      external.publish();
      await hudShows(external.name, external.hp);
      await waitFor(() => localStates.every((id) => network.closed.has(id)), 'the Local consumer to close');
      await bodyLacks(local.name);
      await assertPreferences('Look', alert);

      // The context is valid on both routes; a new action reaches only the External endpoint, once.
      const retired = await local.consumer();
      served = await external.consumer();
      await invokeSaved('Look');
      served.answer(await served.dispatch());
      await waitFor(
        async () => (await actionFeedback())?.startsWith('Forwarded'),
        'the forwarded External action',
      );
      ok(retired.idle(), 'The retired Local route received an action');
      ok(onlySocketsTo('ws://127.0.0.1:8789/', before), 'The External page contacted the Local endpoint');

      await openManager();
      await summaryShows('In use', 'Own SSH tunnel');
      await dialogLacks(PENDING);
      await choose('client-location', 'local');
      const forwarded = socketsTo(FORWARD_STATE).map(({ id }) => id);
      before = await saveAndConnect();
      ok(configIs({ mode: 'local' }), 'Local was not saved');
      local.publish();
      await hudShows(local.name, local.hp);
      await waitFor(() => forwarded.every((id) => network.closed.has(id)), 'the External consumer to close');
      ok(onlySocketsTo('ws://127.0.0.1:8787/', before), 'The Local page contacted the External endpoint');
      await bodyLacks(external.name);
      await assertPreferences('Look', alert);
      await openManager();
      await summaryShows('In use', 'This computer');
      await dialogLacks(PENDING);
      await screenshot('installed-live-switch.png');
      await closeManager('footer', MANAGER_TRIGGER);
    } finally {
      local.close();
      external.close();
    }
  },
};

async function reportInstalledUiFailure(error) {
  const calls = [...String(error?.stack).matchAll(/test-installed-connection\.mjs:(\d+):\d+/g)]
    .slice(0, 8)
    .map((match) => Number(match[1]));
  console.error('Installed interaction evidence:', JSON.stringify({ calls, click: clicks.report() }));
  const viewport = await evaluate(`(() => {
    const connection = document.querySelector('.connection-dialog');
    const action = document.querySelector('.action-dialog');
    const active = document.activeElement;
    const box = element => {
      if (!element) return null;
      const {x, y, width, height} = element.getBoundingClientRect();
      return {x, y, width, height, visible: element.getClientRects().length > 0};
    };
    const controls = [...(connection?.querySelectorAll('input, button, summary, #managed-check-help, #managed-check-status') ?? [])]
      .filter(el => el.getClientRects().length);
    const view = document.querySelector('input[name="display-mode"]:checked')?.value;
    return {
      size: [innerWidth, innerHeight, outerWidth, outerHeight],
      screen: [screen.width, screen.height, screen.availWidth, screen.availHeight],
      scale: devicePixelRatio,
      layout: ['compact', 'expanded'].includes(view) ? view : null,
      visibility: document.visibilityState,
      documentFocus: document.hasFocus(),
      focus: !active || active === document.body ? 'body-or-none' :
        connection?.contains(active) ? 'connection-dialog' :
        action?.contains(active) ? 'action-dialog' :
        active.matches(${J(MANAGE)}) ? 'manage-trigger' :
        active.matches(${J(SETUP_TRIGGER)}) ? 'setup-trigger' : 'other',
      settings: box(document.querySelector(${J(MANAGE)})),
      expanded: box(document.querySelector('label:has(input[name="display-mode"][value="expanded"])')),
      connection: box(connection),
      controlCount: controls.length,
      controls: controls.slice(0, 32).map(box),
      action: box(action),
      actionInput: box(action?.querySelector('input[type="text"]')),
    };
  })()`).catch(() => 'unavailable');
  console.error('Installed viewport evidence:', JSON.stringify(viewport));
}

const environment = browser ? 'Controlled Chromium' : 'Installed';
try {
  if (!Object.hasOwn(phases, phase)) throw new Error(`Unknown phase ${phase}`);
  const fresh = ['first', 'deferred', 'invalid', 'managed-round-trip', 'server-setup-capability'].includes(
    phase,
  );
  await cdp('Network.enable');
  if (browser) {
    const source =
      `(${setupManagedCheckBrowser})()` +
      (phase === 'browser-server-setup' ? `;\n(${setupServerSetupBrowser})()` : '');
    await cdp('Page.addScriptToEvaluateOnNewDocument', { source });
    await reloadPage();
  } else if (!['managed-diagnostic', 'managed-round-trip', 'server-setup-capability'].includes(phase)) {
    // Imp's own first navigation must commit first; reloading a pending navigation would cancel it.
    await waitFor(
      () =>
        evaluate(`location.href === ${J(pageUrl)} && document.readyState === 'complete'`).catch(() => false),
      'the first Imp page',
    );
    // A fresh page booted after attaching makes every consumer and action socket of the phase observable.
    await reloadPage();
  }
  if (!fresh) {
    await waitFor(() => visible('button[aria-label="Settings"]'), 'the configured HUD');
    ok(!(await visible(SETUP_TRIGGER)), 'A configured desktop offered first-use setup');
  }
  await phases[phase]();
  if (['first', 'invalid'].includes(phase)) {
    ok(network.created.length === 0, 'An inactive desktop attempted a consumer or action connection');
  }
  process.stdout.write(`${environment} connection UI phase ${phase} passed.\n`);
} catch (error) {
  // Messages are fixed strings, but redact token- and digest-shaped runs in case a CDP error carries one.
  const message = String(error?.message).replace(/[A-Za-z0-9_-]{40,}/g, '[redacted]');
  console.error(`${environment} connection UI phase ${phase} failed: ${message}`);
  process.exitCode = 1;
  if (diagnoseInstalled) {
    const reported = await Promise.race([
      reportInstalledUiFailure(error).then(() => true),
      delay(1000, false, { ref: false }),
    ]).catch(() => false);
    if (!reported) console.error('Installed failure evidence: incomplete');
  }
  if (phase === 'managed-diagnostic') {
    const text = await status().catch(() => null);
    const category = Object.entries(CHECK_COPY).find(([, prefix]) => text?.startsWith(prefix))?.[0];
    console.error(`Installed Managed status: ${category ?? (text ? 'other' : 'empty')}`);
  }
  if (phase === 'switch') {
    const text = await actionFeedback().catch(() => null);
    console.error('Installed action state:', {
      feedback:
        Object.entries(ACTION_COPY).find(([, prefix]) => text?.startsWith(prefix))?.[0] ??
        (text ? 'other' : 'none'),
      localActions: socketsTo(LOCAL_ACTION).length,
      forwardActions: socketsTo('ws://127.0.0.1:8789/action').length,
    });
  }
  // Allowlisted booleans/enums only. Never print the form, configuration object or native error.
  const state = await evaluate(`(() => {
    const d = document.querySelector('.connection-dialog');
    const selected = name => d?.querySelector('input[name="' + name + '"]:checked')?.value;
    return { open: !!d, local: selected('client-location') === 'local',
      external: selected('remote-method') === 'external', submitEnabled: !!d?.querySelector('button[type=submit]:enabled'),
      error: !!d?.querySelector('.error'), saved: !!d?.querySelector('.saved-message'),
      pending: !!d?.innerText.includes('Saved for next launch'), page: location.href === ${J(pageUrl)},
      mounted: !!document.getElementById('app')?.childElementCount };
  })()`).catch(() => null);
  console.error('Installed form state:', state);
} finally {
  if (clipboardUsed && !clearClipboard()) {
    console.error('The synthetic clipboard text could not be cleared');
    process.exitCode = 1;
  }
  if (browser) await closeBrowser().catch(() => {});
  socket.close();
}
