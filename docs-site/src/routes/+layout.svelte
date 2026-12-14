<script lang="ts">
  import { onMount } from "svelte";
  import type { Snippet } from "svelte";
  import { page } from "$app/state";

  import SearchDialog from "#lib/components/SearchDialog.svelte";
  import Sidebar from "#lib/components/Sidebar.svelte";
  import ThemeToggle from "#lib/components/ThemeToggle.svelte";
  import Toc from "#lib/components/Toc.svelte";
  import { initLeave } from "#lib/leave.ts";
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

  onMount(() => {
    const stopLeave = initLeave();
    const stopToc = initToc();
    const stopSearch = initSearch();
    return () => {
      stopLeave();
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
    <Toc items={toc} variant="inline" />
    {@render children()}
    <footer class="page-footer">
      <a href="{repoUrl}/blob/main/{file}">Edit this page on GitHub</a>
    </footer>
  </main>
  <aside class="toc-side">
    <Toc items={toc} variant="side" />
  </aside>
</div>

<SearchDialog />
