import assert from 'node:assert/strict';
import test from 'node:test';

import { createClickTracker } from './installed-click-evidence.mjs';

const tracker = () => createClickTracker(() => 0);

test('no interaction reports unavailable evidence', () => {
  assert.deepEqual(tracker().report(), { evidence: 'unavailable' });
});

test('a failed targeting attempt never inherits the preceding click observation', () => {
  const t = tracker();
  const first = t.begin();
  t.dispatching(first, { x: 1, y: 2 });
  t.acknowledged(first);
  t.observed(first, { id: first, received: true, matched: true });
  const second = t.begin(); // targeting never succeeds, so nothing is observed for it
  const report = t.report();
  assert.equal(report.id, second);
  assert.equal(report.stage, 'targeting');
  assert.equal(report.dom, 'none');
  assert.equal(report.evidence, 'partial');
  assert.equal(report.received, undefined);
});

test('a stale page observation is unavailable, not delivery evidence', () => {
  const t = tracker();
  const first = t.begin();
  t.observed(first, { id: first, received: true, matched: true });
  const second = t.begin();
  t.dispatching(second, { x: 3, y: 4 });
  t.acknowledged(second);
  t.observed(second, { id: first, received: true, matched: true });
  assert.equal(t.report().dom, 'unavailable');
  assert.equal(t.report().evidence, 'partial');
  t.observed(second, undefined);
  assert.equal(t.report().dom, 'unavailable');
});

test('a late result for a retired interaction is ignored', () => {
  const t = tracker();
  const first = t.begin();
  const second = t.begin();
  t.acknowledged(first);
  t.observed(first, { id: first, received: true, matched: true });
  assert.equal(t.report().id, second);
  assert.equal(t.report().stage, 'targeting');
  assert.equal(t.report().dom, 'none');
});

test('a label click that reaches its control is captured with both events matched', () => {
  const t = tracker();
  const id = t.begin();
  t.dispatching(id, { x: 5, y: 6 });
  t.acknowledged(id);
  t.observed(id, { id, received: true, matched: true });
  assert.deepEqual(t.report(), {
    evidence: 'captured',
    id,
    stage: 'acknowledged',
    dom: 'captured',
    received: true,
    matched: true,
    point: { x: 5, y: 6 },
    keyboardAfter: false,
    elapsedMs: 0,
  });
});

test('a click that missed its target is captured as received but unmatched', () => {
  const t = tracker();
  const id = t.begin();
  t.observed(id, { id, received: true, matched: false });
  assert.equal(t.report().matched, false);
});

test('later keyboard input is flagged and never changes the mouse observation', () => {
  const t = tracker();
  const id = t.begin();
  t.observed(id, { id, received: false, matched: false });
  t.keyboard();
  const report = t.report();
  assert.equal(report.keyboardAfter, true);
  assert.equal(report.received, false);
  assert.equal(report.dom, 'captured');
});
