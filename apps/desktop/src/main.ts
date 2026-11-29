import { mount } from 'svelte';

import './app.css';
import App from './App.svelte';
import { createRuntimeClients } from './lib/config.ts';
import { restoreManagedCheckState } from './lib/tunnel.ts';

const target = document.getElementById('app');

if (target === null) {
  throw new Error('Imp could not find its application root.');
}

// Native state outlives this page; restore what a reload would otherwise forget.
void restoreManagedCheckState();
const runtime = await createRuntimeClients();

mount(App, {
  target,
  props: runtime,
});
