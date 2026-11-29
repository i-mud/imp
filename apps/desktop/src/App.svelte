<script lang="ts">
  import { onMount } from 'svelte';

  import Hud from './components/Hud.svelte';
  import type { AppRuntime } from './lib/config.ts';
  import { HudStore } from './lib/hud/store.svelte.ts';

  let { source, actionSink, setupState, routeIssue }: AppRuntime = $props();
  let store = $state.raw<HudStore>();

  onMount(() => {
    if (source === undefined) return;
    const activeStore = new HudStore();
    activeStore.attach(source);
    store = activeStore;
    return () => activeStore.detach();
  });

  // A route change retires this consumer first; a definitive refusal restarts it on the same route.
  const consumer = {
    suspend: () => store?.detach(),
    resume: () => {
      if (store && source) store.attach(source);
    },
  };
</script>

{#if setupState}
  <Hud {setupState} {routeIssue} />
{:else if store && actionSink}
  {@const activeStore = store}
  <Hud
    model={activeStore.model}
    {actionSink}
    {consumer}
    subscribeText={(listener) => activeStore.subscribeText(listener)}
  />
{/if}
