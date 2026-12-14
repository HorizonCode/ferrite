<script lang="ts">
  import { onMount } from "svelte";
  import type { Snippet } from "svelte";
  import { fade } from "svelte/transition";
  import { page } from "$app/state";

  import SearchDialog from "#lib/components/SearchDialog.svelte";
  import Sidebar from "#lib/components/Sidebar.svelte";
  import ThemeToggle from "#lib/components/ThemeToggle.svelte";
  import Toc from "#lib/components/Toc.svelte";
  import type { TocItem } from "#lib/markdown.ts";
  import { initSearch } from "#lib/search.ts";
  import { initToc } from "#lib/toc.ts";

  import type { LayoutData } from "./$types";

  let { data, children }: { data: LayoutData; children: Snippet } = $props();

  const repoUrl = $derived(data.repoUrl);
  const slug = $derived((page.data.slug as string | undefined) ?? "index");
  const toc = $derived((page.data.toc as TocItem[] | undefined) ?? []);
  const title = $derived((page.data.title as string | undefined) ?? "Ferrite docs");
  const file = $derived((page.data.file as string | undefined) ?? "");

  // A page change fades the article and its table of contents out, then loads
  // the next page, which fades in. Readers who ask for less motion skip it.
  const reduced =
    typeof window !== "undefined" && window.matchMedia("(prefers-reduced-motion: reduce)").matches;
  const fadeIn = reduced ? 0 : 200;
  const fadeOut = reduced ? 0 : 120;

  let leaving = $state(false);
  let destination = "";
  let navigated = false;

  function leaveNow(): void {
    if (navigated || !destination) return;
    navigated = true;
    location.href = destination;
  }

  /** One click on a link to another page starts the fade, then the load. */
  function onclick(event: MouseEvent): void {
    if (leaving || event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    if (!(event.target instanceof Element)) return;

    const link = event.target.closest("a[href]");
    if (!(link instanceof HTMLAnchorElement)) return;
    if ((link.target && link.target !== "_self") || link.hasAttribute("download")) return;

    const url = new URL(link.href, location.href);
    if (url.origin !== location.origin) return;
    // A link to another spot on this page stays here; the browser scrolls.
    if (url.pathname === location.pathname && url.search === location.search) return;

    event.preventDefault();
    destination = url.href;
    leaving = true;
    // A paused tab may not finish the fade, so the load gets its own deadline.
    window.setTimeout(leaveNow, fadeOut + 250);
  }

  function reset(): void {
    // A page taken from the browser cache returns as it was left.
    leaving = false;
    destination = "";
    navigated = false;
  }

  onMount(() => {
    const stopToc = initToc();
    const stopSearch = initSearch();
    return () => {
      stopToc();
      stopSearch();
    };
  });
</script>

<svelte:head>
  <title>{title}</title>
  <meta name="theme-color" content="#e9e7e2" media="(prefers-color-scheme: light)" />
  <meta name="theme-color" content="#111114" media="(prefers-color-scheme: dark)" />
</svelte:head>

<svelte:window onpageshow={reset} />
<svelte:body onclick={onclick} />

<header class="topbar">
    <a class="brand" href="index.html">
      <img class="logo-light" src="assets/ferrite-icon-light.svg" alt="" width="24" height="24" />
      <img class="logo-dark" src="assets/ferrite-icon-dark.svg" alt="" width="24" height="24" />
      <span>Ferrite docs</span>
    </a>
    <div class="topbar-actions">
      <nav class="topnav">
        <a href="index.html">Overview</a>
        <a href="installation.html">Install</a>
        <a href="features.html">Features</a>
        <a href="commands.html">Commands</a>
        <a href={repoUrl} rel="noopener">GitHub</a>
      </nav>
      <button
        id="search-open"
        class="search-open"
        type="button"
        aria-label="Search the docs"
        aria-haspopup="dialog"
      >
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"
          ><circle cx="11" cy="11" r="7" /><path d="m20.5 20.5-4.2-4.2" /></svg
        >
        <span class="search-label">Search</span>
        <kbd>/</kbd>
      </button>
      <ThemeToggle />
    </div>
  </header>

  <div class="shell">
    <Sidebar {slug} />
    <main class="content">
      {#if !leaving}
        <div
          in:fade={{ duration: fadeIn }}
          out:fade={{ duration: fadeOut }}
          onoutroend={leaveNow}
        >
          <Toc items={toc} variant="inline" />
          {@render children()}
          <footer class="page-footer">
            <a href="{repoUrl}/blob/main/{file}">Edit this page on GitHub</a>
          </footer>
        </div>
      {/if}
    </main>
    <aside class="toc-side">
      {#if !leaving}
        <div in:fade={{ duration: fadeIn }} out:fade={{ duration: fadeOut }}>
          <Toc items={toc} variant="side" />
        </div>
      {/if}
    </aside>
  </div>

  <SearchDialog />
