<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import { LoaderCircle, RotateCcw } from "@lucide/svelte";

  import {
    BUILTINS,
    colorFor,
    DEFAULT_STYLE,
    PLACEHOLDERS,
    parseFields,
    readStyle,
    renderEmbed,
    styleSettings,
    type EmbedStyle,
    type ImageMode,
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

  const IMAGE_MODES: { id: ImageMode; label: string }[] = [
    { id: "off", label: "Off" },
    { id: "card", label: "Card" },
    { id: "url", label: "URL" },
  ];

  function sampleFor(event: string) {
    return SAMPLES[event] ?? { code: 1, message: "" };
  }

  function freshStyle(): EmbedStyle {
    return {
      ...DEFAULT_STYLE,
      builtins: [...DEFAULT_STYLE.builtins],
      custom: [],
    };
  }

  let style = $state<EmbedStyle>(freshStyle());
  let customText = $state("");
  let previewEvent = $state("error");
  let cardUrl = $state("");
  let saving = $state(false);
  let error = $state("");
  // The last settings load the editor copied; plain, so it cannot loop.
  let applied = -1;

  function copyFrom(values: Record<string, string>) {
    style = readStyle(values);
    customText = style.custom.map((field) => `${field.label} = ${field.value}`).join("\n");
  }

  // The dialog reloads the settings after a save. Follow that load, but leave
  // the edits alone while the user types.
  $effect(() => {
    if (revision !== applied) {
      applied = revision;
      copyFrom(values);
    }
  });

  // The daemon draws the card, so the preview is the picture Discord gets.
  // Wait for a pause in the edits: a colour picker sends many changes.
  // The picture arrives as a blob URL, so the token stays in a header.
  let cardSerial = 0;

  function releaseCard() {
    if (!cardUrl) return;
    URL.revokeObjectURL(cardUrl);
    cardUrl = "";
  }

  $effect(() => {
    if (style.imageMode !== "card") {
      // The fetch reads the state it needs; the effect must not depend on it.
      untrack(releaseCard);
      return;
    }
    const query = {
      event: previewEvent,
      name: "api",
      message: sampleFor(previewEvent).message,
      size: style.cardSize,
      bg: style.cardBackground,
      accent: style.cardAccent,
      revision,
    };
    const timer = setTimeout(async () => {
      const serial = ++cardSerial;
      try {
        const url = await api.cardImage(query);
        if (serial !== cardSerial) {
          URL.revokeObjectURL(url);
          return;
        }
        if (cardUrl) URL.revokeObjectURL(cardUrl);
        cardUrl = url;
      } catch {
        // Keep the last picture; the placeholder shows when none was drawn.
      }
    }, 150);
    return () => clearTimeout(timer);
  });

  onDestroy(() => {
    cardSerial += 1;
    releaseCard();
  });

  // The colour the card uses now: the accent, or the colour of the event.
  // When the accent is empty the card follows the event, so an error is red.
  const accentColour = $derived(style.cardAccent || colorFor(style, previewEvent));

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
    const order = BUILTINS.map((field) => field.id) as string[];
    const next = style.builtins.filter((field) => field !== id);
    if (on) next.push(id as (typeof BUILTINS)[number]["id"]);
    next.sort((a, b) => order.indexOf(a) - order.indexOf(b));
    style.builtins = next;
  }

  function reset() {
    style = freshStyle();
    customText = "";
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
  <div class="grid gap-3 lg:grid-cols-[minmax(0,1fr)_21rem] lg:items-start">
    <div class="order-2 grid gap-3 sm:grid-cols-2 lg:order-1">
      <section class="space-y-2 rounded-md border border-[var(--line)] p-2.5">
        <p class="text-[10px] font-semibold uppercase tracking-wide text-[var(--muted)]">Header</p>
        <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-author">
          <span class="text-[var(--ink)]">Small text above the title</span>
          <input
            id="embed-author"
            class="text-input w-full font-mono"
            bind:value={style.author}
            placeholder={"Ferrite on {host}"}
            spellcheck="false"
          />
        </label>
        <div class="grid gap-1.5">
          <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-author-icon">
            <span class="text-[var(--ink)]">Icon URL</span>
            <input
              id="embed-author-icon"
              class="text-input w-full font-mono"
              bind:value={style.authorIcon}
              placeholder="https://…"
              spellcheck="false"
            />
          </label>
          <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-author-url">
            <span class="text-[var(--ink)]">Link</span>
            <input
              id="embed-author-url"
              class="text-input w-full font-mono"
              bind:value={style.authorUrl}
              placeholder="https://…"
              spellcheck="false"
            />
          </label>
        </div>
      </section>

      <section class="space-y-2 rounded-md border border-[var(--line)] p-2.5">
        <p class="text-[10px] font-semibold uppercase tracking-wide text-[var(--muted)]">Text</p>
        <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-title">
          <span class="text-[var(--ink)]">Title</span>
          <input
            id="embed-title"
            class="text-input w-full font-mono"
            bind:value={style.title}
            placeholder={"{app} · {event}"}
            spellcheck="false"
          />
        </label>
        <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-title-url">
          <span class="text-[var(--ink)]">Title link</span>
          <input
            id="embed-title-url"
            class="text-input w-full font-mono"
            bind:value={style.titleUrl}
            placeholder="https://…"
            spellcheck="false"
          />
        </label>
        <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-description">
          <span class="text-[var(--ink)]">Description</span>
          <Textarea
            id="embed-description"
            rows={2}
            class="text-xs"
            bind:value={style.description}
            placeholder={"{message}"}
            spellcheck="false"
          />
        </label>
      </section>

      <section class="space-y-2 rounded-md border border-[var(--line)] p-2.5">
        <p class="text-[10px] font-semibold uppercase tracking-wide text-[var(--muted)]">Fields</p>
        <div class="flex flex-wrap gap-1 text-[11px] text-[var(--muted)]">
          {#each BUILTINS as field (field.id)}
            <label
              class="flex cursor-pointer items-center gap-1 rounded-md border border-[var(--line)] px-2 py-1"
            >
              <input
                type="checkbox"
                class="h-3 w-3"
                checked={style.builtins.includes(field.id)}
                onchange={(event) => toggle(field.id, event.currentTarget.checked)}
              />
              <span>{field.label}</span>
            </label>
          {/each}
        </div>
        <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-custom">
          <span class="text-[var(--ink)]">Fields of your own, one per line</span>
          <Textarea
            id="embed-custom"
            rows={2}
            class="font-mono text-xs"
            value={customText}
            placeholder={"Host = {host}"}
            spellcheck="false"
            oninput={(event) => {
              customText = event.currentTarget.value;
              style.custom = parseFields(customText).custom;
            }}
          />
          <span>Write <code>Label = value</code>. Placeholders work here too.</span>
        </label>
      </section>

      <section class="space-y-2 rounded-md border border-[var(--line)] p-2.5">
        <p class="text-[10px] font-semibold uppercase tracking-wide text-[var(--muted)]">Pictures</p>
        <div class="flex gap-1">
          {#each IMAGE_MODES as mode (mode.id)}
            <button
              type="button"
              class="flex-1 rounded-md border border-[var(--line)] px-2 py-1 text-[11px] font-semibold"
              class:bg-[var(--accent-soft)]={style.imageMode === mode.id}
              class:text-[var(--ink)]={style.imageMode === mode.id}
              class:text-[var(--muted)]={style.imageMode !== mode.id}
              aria-pressed={style.imageMode === mode.id}
              onclick={() => (style.imageMode = mode.id)}
            >
              {mode.label}
            </button>
          {/each}
        </div>
        <p class="text-[10px] leading-snug text-[var(--muted)]">
          Card draws a PNG for each alert and sends it with the message. URL shows a picture you
          host.
        </p>
        {#if style.imageMode === "url"}
          <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-image">
            <span class="text-[var(--ink)]">Image URL</span>
            <input
              id="embed-image"
              class="text-input w-full font-mono"
              bind:value={style.imageUrl}
              placeholder="https://…"
              spellcheck="false"
            />
          </label>
        {/if}
        <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-thumbnail">
          <span class="text-[var(--ink)]">Thumbnail URL</span>
          <input
            id="embed-thumbnail"
            class="text-input w-full font-mono"
            bind:value={style.thumbnail}
            placeholder="https://…"
            spellcheck="false"
          />
        </label>
        {#if style.imageMode === "card"}
          <div class="grid gap-1.5">
            <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-card-size">
              <span class="text-[var(--ink)]">Card size</span>
              <input
                id="embed-card-size"
                class="text-input w-full font-mono"
                bind:value={style.cardSize}
                placeholder="1200x400"
                spellcheck="false"
              />
            </label>
            <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-card-bg">
              <span class="text-[var(--ink)]">Back colour</span>
              <span class="flex h-6 items-center gap-1.5">
                <input
                  id="embed-card-bg"
                  type="color"
                  class="h-6 w-10 cursor-pointer rounded border border-[var(--line)] bg-transparent p-0"
                  bind:value={style.cardBackground}
                  aria-label="Card background colour"
                />
                <span class="font-mono text-[10px] uppercase">{style.cardBackground}</span>
              </span>
            </label>
          </div>
          <div class="space-y-1 rounded-md border border-[var(--line)] px-2 py-1.5">
            <label class="flex cursor-pointer items-start gap-1.5 text-[11px]">
              <input
                type="checkbox"
                class="mt-0.5 h-3 w-3"
                checked={!style.cardAccent}
                onchange={(event) => {
                  style.cardAccent = event.currentTarget.checked ? "" : accentColour;
                }}
              />
              <span>
                <span class="text-[var(--ink)]">Accent follows the event colour</span>
                <span class="block text-[10px] leading-snug text-[var(--muted)]">
                  An error is red, a restart amber, other events blue. Turn this off to use one
                  colour for every event.
                </span>
              </span>
            </label>
            <div class="flex items-center gap-2 text-[11px] text-[var(--muted)]">
              <span class="w-20 text-[var(--ink)]">Accent</span>
              <input
                id="embed-card-accent"
                type="color"
                class="h-6 w-10 cursor-pointer rounded border border-[var(--line)] bg-transparent p-0 disabled:cursor-not-allowed disabled:opacity-40"
                disabled={!style.cardAccent}
                value={accentColour}
                oninput={(event) => (style.cardAccent = event.currentTarget.value)}
                aria-label="Card accent colour"
              />
              <span class="font-mono text-[10px] uppercase">{accentColour}</span>
            </div>
          </div>
        {/if}
      </section>

      <section class="space-y-2 rounded-md border border-[var(--line)] p-2.5">
        <p class="text-[10px] font-semibold uppercase tracking-wide text-[var(--muted)]">Footer</p>
        <div class="grid gap-1.5">
          <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-footer">
            <span class="text-[var(--ink)]">Text</span>
            <input
              id="embed-footer"
              class="text-input w-full font-mono"
              bind:value={style.footer}
              placeholder="Ferrite"
              spellcheck="false"
            />
          </label>
          <label class="block space-y-1 text-[11px] text-[var(--muted)]" for="embed-footer-icon">
            <span class="text-[var(--ink)]">Icon URL</span>
            <input
              id="embed-footer-icon"
              class="text-input w-full font-mono"
              bind:value={style.footerIcon}
              placeholder="https://…"
              spellcheck="false"
            />
          </label>
        </div>
        <label class="flex cursor-pointer items-center gap-1 text-[11px] text-[var(--muted)]">
          <input type="checkbox" class="h-3 w-3" bind:checked={style.timestamp} />
          <span>Show the time</span>
        </label>
      </section>

      <section class="space-y-2 rounded-md border border-[var(--line)] p-2.5">
        <p class="text-[10px] font-semibold uppercase tracking-wide text-[var(--muted)]">Colours</p>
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
      </section>

      <p class="text-[10px] leading-snug text-[var(--muted)] sm:col-span-2">
        Placeholders: {PLACEHOLDERS.join(" ")}. An unknown placeholder stays as typed. An empty
        title, description or footer is left out.
      </p>
    </div>

    <div
      class="order-1 space-y-1.5 lg:order-2 lg:sticky lg:top-0 lg:bg-[var(--surface)] lg:pt-1 lg:pb-2"
    >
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
            {#if preview.author}
              <div class="flex items-center gap-1">
                {#if preview.authorIcon}
                  <img class="h-4 w-4 rounded-full object-cover" src={preview.authorIcon} alt="" />
                {/if}
                <p class="break-words text-[10px] font-semibold text-[#f2f3f5]">
                  {preview.author}
                </p>
              </div>
            {/if}
            <div class="flex gap-2">
              <div class="min-w-0 flex-1 space-y-1">
                {#if preview.title}
                  <p
                    class="break-words text-xs font-semibold"
                    class:text-[#00a8fc]={preview.titleUrl}
                    class:text-[#f2f3f5]={!preview.titleUrl}
                  >
                    {preview.title}
                  </p>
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
            {#if preview.imageUrl}
              <img class="w-full rounded object-cover" src={preview.imageUrl} alt="" />
            {/if}
            {#if preview.card}
              {#if cardUrl}
                <img class="w-full rounded" src={cardUrl} alt="Alert card" />
              {:else}
                <div class="h-20 w-full animate-pulse rounded bg-[#232428]"></div>
              {/if}
            {/if}
            {#if preview.fields.length > 0}
              <div class="grid grid-cols-3 gap-x-2 gap-y-1">
                {#each preview.fields as field, index (index)}
                  <div class="min-w-0" class:col-span-3={!field.inline}>
                    <p class="text-[9px] font-semibold uppercase tracking-wide text-[#b5bac1]">
                      {field.label}
                    </p>
                    <p class="whitespace-pre-wrap break-words text-[11px] text-[#dbdee1]">
                      {field.value}
                    </p>
                  </div>
                {/each}
              </div>
            {/if}
            {#if preview.footer || preview.timestamp}
              <div class="flex items-center gap-1 border-t border-[#3f4147] pt-1">
                {#if preview.footerIcon}
                  <img class="h-3 w-3 rounded-full object-cover" src={preview.footerIcon} alt="" />
                {/if}
                {#if preview.footer}
                  <span class="text-[9px] text-[#949ba4]">{preview.footer}</span>
                {/if}
                {#if preview.timestamp}
                  <span class="text-[9px] text-[#949ba4]">
                    {preview.footer ? "•" : ""} Today at {time}
                  </span>
                {/if}
              </div>
            {/if}
          </div>
        </div>
      </div>
      <p class="text-[10px] text-[var(--muted)]">
        Sample data: app api, host web-01. The card is a real picture from the daemon.
      </p>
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
