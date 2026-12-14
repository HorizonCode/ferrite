<script lang="ts">
  import { pagesIn, sections } from "#lib/pages.ts";

  let { slug }: { slug: string } = $props();
</script>

<aside class="sidebar" aria-label="Documentation">
  <nav>
    {#each sections as section}
      <div class="nav-section">
        <p class="nav-title">{section}</p>
        <ul>
          {#each pagesIn(section) as entry}
            <li>
              <a
                href="{entry.slug}.html"
                class={entry.slug === slug ? "active" : ""}
                aria-current={entry.slug === slug ? "page" : undefined}>{entry.label}</a
              >
            </li>
          {/each}
        </ul>
      </div>
    {/each}
  </nav>
</aside>
