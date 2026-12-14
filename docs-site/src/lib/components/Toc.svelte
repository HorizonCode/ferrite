<script lang="ts">
  import type { TocItem } from "#lib/markdown.ts";

  // The same list twice: the sticky one on the right, and the one that narrow
  // screens show above the article.
  let { items = [], variant = "side" }: { items?: TocItem[]; variant?: "side" | "inline" } =
    $props();
</script>

{#if items.length}
  {#if variant === "side"}
    <nav class="toc" aria-label="On this page">
      <p class="toc-title">On this page</p>
      <ul>
        {#each items as item}
          <li class="toc-level-{item.level}"><a href="#{item.id}">{item.text}</a></li>
        {/each}
      </ul>
    </nav>
  {:else}
    <details class="toc-inline">
      <summary>On this page</summary>
      <ul>
        {#each items as item}
          <li class="toc-level-{item.level}"><a href="#{item.id}">{item.text}</a></li>
        {/each}
      </ul>
    </details>
  {/if}
{/if}
