<script>
  // The engine's own settings for one Settings section, a card per group (see ../fields.svelte.js).
  import Head from './Head.svelte';
  import Ico from './Ico.svelte';
  import Select from './Select.svelte';
  import { FIELD_ICONS } from '../settingsArt.js';
  import { fields, HOSTS, saveField } from '../fields.svelte.js';

  /** @type {{ host: string }} */
  let { host } = $props();

  const groups = $derived(fields.sections.filter((s) => HOSTS[s.id] === host));
  /** a dragged number shows its value before it is saved (keyed by draw, so a redraw shows the saved one) */
  let dragging = $state(/** @type {Record<string, number>} */ ({}));
</script>

{#key fields.drawn}
  {#each groups as section (section.id)}
    <section class="card">
      <Head title={section.title} text={section.hint} />
      {#each section.fields as field (field.id)}
        <div class="setting">
          {#if FIELD_ICONS[/** @type {keyof typeof FIELD_ICONS} */ (field.id)]}<Ico n={FIELD_ICONS[/** @type {keyof typeof FIELD_ICONS} */ (field.id)]} />{/if}
          <div class="text">
            <div class="name">{field.label}</div>
            {#if field.hint}<div class="hint">{field.hint}</div>{/if}
          </div>
          <div class="control">
            {#if field.kind === 'toggle'}
              <label class="switch" aria-label={field.label}>
                <input type="checkbox" checked={!!field.value} onchange={(e) => saveField(field.id, e.currentTarget.checked)} /><span class="track"></span>
              </label>
            {:else if field.kind === 'number' && (field.max - field.min) / field.step > 300}
              <!-- a very wide range (a port number) is typed, not dragged -->
              <input type="number" min={field.min} max={field.max} step={field.step} value={field.value} style="width:110px" aria-label={field.label}
                onchange={(e) => saveField(field.id, Number(e.currentTarget.value))} />
            {:else if field.kind === 'number'}
              <input type="range" min={field.min} max={field.max} step={field.step} value={field.value} aria-label={field.label}
                oninput={(e) => (dragging[fields.drawn + field.id] = Number(e.currentTarget.value))} onchange={(e) => saveField(field.id, Number(e.currentTarget.value))} />
              <span class="num">{(dragging[fields.drawn + field.id] ?? Number(field.value)).toString()}</span>
            {:else if field.options}
              <!-- toggle, number and choice are the only kinds in these sections (glossary and colour are Voice and Overlay ones) -->
              <!-- values compared as JSON, so a number and a string never look alike -->
              <Select value={JSON.stringify(field.value)} label={field.label}
                options={field.options.map((/** @type {any} */ o) => ({ value: JSON.stringify(o.value), label: o.label }))}
                onchange={(v) => saveField(field.id, JSON.parse(v))} />
            {/if}
          </div>
        </div>
      {/each}
    </section>
  {/each}
{/key}
