<script lang="ts">
  import { LoaderCircle, RotateCcw } from "@lucide/svelte";

  import {
    DEFAULT_STYLE,
    FIELD_LABELS,
    PLACEHOLDERS,
    readStyle,
    renderEmbed,
    styleSettings,
    type EmbedStyle,
  } from "$lib/alert-embed";
  import { api } from "$lib/api";
  import Button from "$lib/components/ui/button/button.svelte";
  import Textarea from "$lib/components/ui/textarea/textarea.svelte";

  type Props = {
    values: Record<string, string>;
    /** Goes up on each settings load, so the editor copies the new values. */
    revision: number;
    onError: (value: unknown) => string;
    onSaved?: () => Promise<void> | void;
  };

  let { values, revision, onError, onSaved }: Props = $props();

  const SAMPLES: Record<string, { code: number | null; message: string }> = {
    error: { code: 1, message: "Gave up after 16 restarts" },
    restart: { code: 1, message: "Exited with code 1; restarting" },
    "health-failed": {
      code: null,
      message: "Health check http://127.0.0.1:3000/health failed 3 times",
    },
  };

  const EVENTS = [
    { id: "error", label: "Error" },
    { id: "restart", label: "Restart" },
    { id: "health-failed", label: "Health" },
  ];

  const TITLE_HINT = "{app} · {event}";
  const DESCRIPTION_HINT = "{message}";

  function sampleFor(event: string) {
    return SAMPLES[event] ?? { code: 1, message: "" };
  }

  let style = $state<EmbedStyle>({ ...DEFAULT_STYLE, fields: [...DEFAULT_STYLE.fields] });
  let previewEvent = $state("error");
  let saving = $state(false);
  let error = $state("");
  // The last settings load the editor copied; plain, so it cannot loop.
  let applied = -1;

  // The dialog reloads the settings after a save. Follow that load, but leave
  // the edits alone while the user types.
  $effect(() => {
    if (revision !== applied) {
      applied = revision;
      style = readStyle(values);
    }
  });

  const time = new Date().toLocaleTimeString([], { hour: "2-digit", minute: "2-digit" });
  const preview = $derived(
    renderEmbed(
      style,
      {
        id: 3,
        name: "api",
        event: previewEvent,
        code: sampleFor(previewEvent).code,
        message: sampleFor(previewEvent).message,
        host: "web-01",
      },
      time,
    ),
  );

  function toggle(id: string, on: boolean) {
    const order = ["app", "event", "code", "host"];
    const next = style.fields.filter((field) => field !== id);
    if (on) next.push(id);
    next.sort((a, b) => order.indexOf(a) - order.indexOf(b));
    style.fields = next;
  }

  function reset() {
    style = { ...DEFAULT_STYLE, fields: [...DEFAULT_STYLE.fields] };
    error = "";
  }

  async function save() {
    if (saving) return;
    saving = true;
    error = "";
    try {
      // One key per request: the daemon locks the file for each write.
      for (const [key, value] of styleSettings(style)) {
        await api.setConfig(key, value);
      }
      await onSaved?.();
    } catch (value) {
      error = onError(value) || String(value);
    } finally {
      saving = false;
    }
  }
</script>

<div class="space-y-3">
  <div class="grid gap-3 md:grid-cols-[23rem_minmax(0,1fr)]">
    <div class="space-y-2">
      <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-title">
        <span class="font-semibold text-[var(--ink)]">Title</span>
        <input
          id="embed-title"
          class="text-input w-full font-mono"
          bind:value={style.title}
          placeholder={TITLE_HINT}
          spellcheck="false"
        />
      </label>

      <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-description">
        <span class="font-semibold text-[var(--ink)]">Description</span>
        <Textarea
          id="embed-description"
          rows={2}
          class="text-xs"
          bind:value={style.description}
          placeholder={DESCRIPTION_HINT}
          spellcheck="false"
        />
      </label>

      <div class="grid gap-2 sm:grid-cols-2">
        <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-footer">
          <span class="font-semibold text-[var(--ink)]">Footer</span>
          <input
            id="embed-footer"
            class="text-input w-full font-mono"
            bind:value={style.footer}
            placeholder="Ferrite"
            spellcheck="false"
          />
        </label>
        <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-thumbnail">
          <span class="font-semibold text-[var(--ink)]">Thumbnail URL</span>
          <input
            id="embed-thumbnail"
            class="text-input w-full font-mono"
            bind:value={style.thumbnail}
            placeholder="https://example.test/logo.png"
            spellcheck="false"
          />
        </label>
      </div>

      <div class="space-y-1 text-[11px] text-[var(--muted)]">
        <span class="font-semibold text-[var(--ink)]">Fields</span>
        <div class="flex flex-wrap gap-1">
          {#each FIELD_LABELS as field (field.id)}
            <label
              class="flex cursor-pointer items-center gap-1 rounded-md border border-[var(--line)] px-2 py-1"
            >
              <input
                type="checkbox"
                class="h-3 w-3"
                checked={style.fields.includes(field.id)}
                onchange={(event) => toggle(field.id, event.currentTarget.checked)}
              />
              <span>{field.label}</span>
            </label>
          {/each}
        </div>
      </div>

      <div class="space-y-1 text-[11px] text-[var(--muted)]">
        <span class="font-semibold text-[var(--ink)]">Colours</span>
        <div class="grid gap-1">
          <label class="flex items-center gap-2 rounded-md border border-[var(--line)] px-2 py-1">
            <input
              type="color"
              class="h-5 w-6 cursor-pointer rounded border-0 bg-transparent p-0"
              bind:value={style.errorColor}
              aria-label="Failure colour"
            />
            <span class="text-[10px] uppercase tracking-wide">Error</span>
            <span class="ml-auto font-mono text-[10px] uppercase">{style.errorColor}</span>
          </label>
          <label class="flex items-center gap-2 rounded-md border border-[var(--line)] px-2 py-1">
            <input
              type="color"
              class="h-5 w-6 cursor-pointer rounded border-0 bg-transparent p-0"
              bind:value={style.restartColor}
              aria-label="Restart colour"
            />
            <span class="text-[10px] uppercase tracking-wide">Restart</span>
            <span class="ml-auto font-mono text-[10px] uppercase">{style.restartColor}</span>
          </label>
          <label class="flex items-center gap-2 rounded-md border border-[var(--line)] px-2 py-1">
            <input
              type="color"
              class="h-5 w-6 cursor-pointer rounded border-0 bg-transparent p-0"
              bind:value={style.otherColor}
              aria-label="Other events colour"
            />
            <span class="text-[10px] uppercase tracking-wide">Other</span>
            <span class="ml-auto font-mono text-[10px] uppercase">{style.otherColor}</span>
          </label>
        </div>
      </div>

      <p class="text-[10px] leading-snug text-[var(--muted)]">
        Placeholders: {PLACEHOLDERS.join(" ")}. An unknown placeholder stays as typed. An empty
        title, description or footer is left out.
      </p>
    </div>

    <div class="space-y-1.5">
      <div class="flex items-center justify-between gap-1">
        <span class="text-[11px] font-semibold text-[var(--ink)]">Preview</span>
        <div class="flex gap-0.5">
          {#each EVENTS as entry (entry.id)}
            <button
              type="button"
              class="rounded px-1.5 py-0.5 text-[10px] font-semibold uppercase tracking-wide"
              class:text-[var(--ink)]={previewEvent === entry.id}
              class:bg-[var(--accent-soft)]={previewEvent === entry.id}
              class:text-[var(--muted)]={previewEvent !== entry.id}
              aria-pressed={previewEvent === entry.id}
              onclick={() => (previewEvent = entry.id)}
            >
              {entry.label}
            </button>
          {/each}
        </div>
      </div>

      <div class="rounded-lg bg-[#313338] p-2.5">
        <div class="flex items-center gap-1.5">
          <span
            class="grid h-5 w-5 place-items-center rounded-full bg-[#5865f2] text-[10px] font-bold text-white"
            >F</span
          >
          <span class="text-xs font-semibold text-[#f2f3f5]">Ferrite</span>
          <span class="rounded bg-[#5865f2] px-1 py-px text-[8px] font-bold uppercase text-white"
            >App</span
          >
        </div>
        <div class="mt-1.5 flex">
          <div class="w-1 shrink-0 rounded-l" style:background={preview.color}></div>
          <div class="min-w-0 flex-1 space-y-1.5 rounded-r bg-[#2b2d31] p-2.5">
            <div class="flex gap-2">
              <div class="min-w-0 flex-1 space-y-1">
                {#if preview.title}
                  <p class="break-words text-xs font-semibold text-[#f2f3f5]">{preview.title}</p>
                {/if}
                {#if preview.description}
                  <p class="whitespace-pre-wrap break-words text-[11px] leading-snug text-[#dbdee1]">
                    {preview.description}
                  </p>
                {/if}
              </div>
              {#if preview.thumbnail}
                <img
                  class="h-16 w-16 shrink-0 overflow-hidden rounded object-cover"
                  src={preview.thumbnail}
                  alt=""
                />
              {/if}
            </div>
            {#if preview.fields.length > 0}
              <div class="grid grid-cols-2 gap-x-2 gap-y-1">
                {#each preview.fields as field (field.label)}
                  <div class="min-w-0">
                    <p class="text-[9px] font-semibold uppercase tracking-wide text-[#b5bac1]">
                      {field.label}
                    </p>
                    <p class="break-words text-[11px] text-[#dbdee1]">{field.value}</p>
                  </div>
                {/each}
              </div>
            {/if}
            {#if preview.footer}
              <p class="border-t border-[#3f4147] pt-1 text-[9px] text-[#949ba4]">
                {preview.footer}
              </p>
            {/if}
          </div>
        </div>
      </div>
      <p class="text-[10px] text-[var(--muted)]">Sample data: app api, host web-01.</p>
    </div>
  </div>

  <div class="flex items-center justify-end gap-2">
    <Button size="sm" variant="outline" onclick={reset} disabled={saving}>
      <RotateCcw />
      Reset
    </Button>
    <Button size="sm" onclick={() => void save()} disabled={saving}>
      {#if saving}<LoaderCircle class="spin" />{/if}
      Save design
    </Button>
  </div>

  {#if error}
    <p class="rounded-md bg-[var(--red-soft)] p-2 text-xs text-[var(--red)]" role="alert">{error}</p>
  {/if}
</div>
