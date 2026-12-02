// Correlates one mouse interaction's targeting, CDP dispatch and DOM observation. The DOM observation
// is read back at that interaction's own release, so later input is never attributed to it.
export function createClickTracker(now = () => performance.now()) {
  let sequence = 0;
  let current = null;
  const update = (id, fields) => {
    if (current?.id === id) Object.assign(current, fields);
  };

  return {
    begin() {
      current = { id: ++sequence, stage: 'targeting', dom: 'none', keyboardAfter: false, started: now() };
      return current.id;
    },
    dispatching: (id, point) => update(id, { stage: 'dispatching', point }),
    acknowledged: (id) => update(id, { stage: 'acknowledged' }),
    // Only an observation stamped with this interaction's id counts; anything else is stale.
    observed(id, observation) {
      if (observation?.id !== id) return update(id, { dom: 'unavailable' });
      update(id, {
        dom: 'captured',
        received: observation.received === true,
        matched: observation.matched === true,
      });
    },
    keyboard() {
      if (current) current.keyboardAfter = true;
    },
    report() {
      if (current === null) return { evidence: 'unavailable' };
      const { id, stage, dom, point, received, matched, keyboardAfter, started } = current;
      return {
        evidence: dom === 'captured' ? 'captured' : 'partial',
        id,
        stage,
        dom,
        ...(dom === 'captured' && { received, matched }),
        point,
        keyboardAfter,
        elapsedMs: Math.round(now() - started),
      };
    },
  };
}
