// Search over the built docs. The index is written before the build and loaded
// when the dialog opens first, so the page load stays small.
//
// A query word that matches nothing is also tried against the words of the
// index, so a small typing mistake still finds the page.

import type { SearchEntry } from "./markdown.ts";

interface IndexEntry extends SearchEntry {
  headingLower: string;
  pageLower: string;
  haystack: string;
}

interface Scored {
  entry: IndexEntry;
  score: number;
  matched: string[];
}

export function initSearch(): () => void {
  const dialog = document.getElementById("search-dialog") as HTMLDialogElement | null;
  if (!dialog) return () => {};

  const input = document.getElementById("search-input") as HTMLInputElement;
  const list = document.getElementById("search-results") as HTMLElement;
  const status = document.getElementById("search-status") as HTMLElement;
  const openButton = document.getElementById("search-open") as HTMLButtonElement;
  const closeButton = document.getElementById("search-close") as HTMLButtonElement;

  let index: IndexEntry[] | null = null;
  let loading: Promise<IndexEntry[]> | null = null;
  let results: Scored[] = [];
  let active = -1;
  let words: Map<string, number> | null = null;
  const nearCache = new Map<string, string[]>();

  function load(): Promise<IndexEntry[]> {
    if (index) return Promise.resolve(index);
    if (!loading) {
      loading = fetch("search-index.json")
        .then((response) => (response.ok ? response.json() : []))
        .then((data: SearchEntry[]) => {
          index = data.map((entry) => {
            return {
              ...entry,
              headingLower: entry.heading.toLowerCase(),
              pageLower: entry.page.toLowerCase(),
              haystack: (
                entry.heading +
                " " +
                entry.page +
                " " +
                entry.anchor +
                " " +
                entry.text
              ).toLowerCase(),
            };
          });
          return index;
        })
        .catch(() => {
          index = [];
          return index;
        });
    }
    return loading;
  }

  /** Every word in the index, with how often it appears. */
  function vocabulary(): Map<string, number> {
    if (words) return words;
    words = new Map();
    for (const entry of index ?? []) {
      for (const word of entry.haystack.split(/[^a-z0-9_]+/)) {
        if (word.length < 3) continue;
        words.set(word, (words.get(word) ?? 0) + 1);
      }
    }
    return words;
  }

  /** Edit distance that also counts two swapped letters as one change. */
  function distance(a: string, b: string): number {
    const grid: number[][] = [];
    for (let i = 0; i <= a.length; i++) grid[i] = [i];
    for (let j = 0; j <= b.length; j++) grid[0][j] = j;
    for (let i = 1; i <= a.length; i++) {
      for (let j = 1; j <= b.length; j++) {
        const cost = a[i - 1] === b[j - 1] ? 0 : 1;
        grid[i][j] = Math.min(grid[i - 1][j] + 1, grid[i][j - 1] + 1, grid[i - 1][j - 1] + cost);
        if (i > 1 && j > 1 && a[i - 1] === b[j - 2] && a[i - 2] === b[j - 1]) {
          grid[i][j] = Math.min(grid[i][j], grid[i - 2][j - 2] + 1);
        }
      }
    }
    return grid[a.length][b.length];
  }

  /** Index words close to a word that found nothing. Short words are left alone. */
  function neighbors(term: string): string[] {
    const cached = nearCache.get(term);
    if (cached) return cached;
    const limit = term.length >= 6 ? 2 : term.length >= 3 ? 1 : 0;
    let found: { word: string; d: number; count: number }[] = [];
    if (limit > 0) {
      vocabulary().forEach((count: number, word: string) => {
        if (word[0] !== term[0]) return;
        if (Math.abs(word.length - term.length) > limit) return;
        const d = distance(term, word);
        if (d > 0 && d <= limit) found.push({ word, d, count });
      });
      found.sort((a, b) => a.d - b.d || b.count - a.count);
      found = found.slice(0, 3);
    }
    const words = found.map((item) => item.word);
    nearCache.set(term, words);
    return words;
  }

  const occurrences = (haystack: string, term: string): number => haystack.split(term).length - 1;

  function escapeHtml(value: string): string {
    return value
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;");
  }

  function escapeRegExp(value: string): string {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  }

  function mark(value: string, terms: string[]): string {
    if (!terms.length) return escapeHtml(value);
    const pattern = new RegExp("(" + terms.map(escapeRegExp).join("|") + ")", "gi");
    let out = "";
    let last = 0;
    value.replace(pattern, (match: string, _group: string, offset: number) => {
      out += escapeHtml(value.slice(last, offset)) + "<mark>" + escapeHtml(match) + "</mark>";
      last = offset + match.length;
      return match;
    });
    return out + escapeHtml(value.slice(last));
  }

  function snippet(entry: IndexEntry, terms: string[]): string {
    const text = entry.text;
    const lower = text.toLowerCase();
    let at = -1;
    for (const term of terms) {
      const found = lower.indexOf(term.toLowerCase());
      if (found >= 0 && (at < 0 || found < at)) at = found;
    }
    if (at < 0) at = 0;
    const start = Math.max(0, at - 48);
    const end = Math.min(text.length, at + 110);
    const slice =
      (start > 0 ? "… " : "") + text.slice(start, end) + (end < text.length ? " …" : "");
    return mark(slice, terms);
  }

  const termsOf = (query: string): string[] => query.toLowerCase().split(/\s+/).filter(Boolean);

  const exists = (term: string): boolean =>
    (index ?? []).some((entry) => entry.haystack.includes(term));

  /**
   * One word per query term. A term that appears nowhere in the index is read
   * as its nearest word once, so the same word is used for every result.
   */
  function plan(terms: string[]): {
    items: { word: string | null; fuzzy: boolean }[];
    corrected: Record<string, string>;
  } {
    const corrected: Record<string, string> = {};
    const items = terms.map((term) => {
      if (exists(term)) return { word: term, fuzzy: false };
      const near = neighbors(term);
      if (!near.length) return { word: null, fuzzy: false };
      corrected[term] = near[0];
      return { word: near[0], fuzzy: true };
    });
    return { items, corrected };
  }

  function search(query: string): { list: Scored[]; corrected: Record<string, string> } {
    const terms = termsOf(query);
    if (!terms.length || !index) return { list: [], corrected: {} };
    const prepared = plan(terms);
    const scored: Scored[] = [];
    for (const entry of index) {
      let score = 0;
      const matched: string[] = [];
      for (const item of prepared.items) {
        if (!item.word) break;
        const inHeading = entry.headingLower.includes(item.word);
        const count = occurrences(entry.haystack, item.word);
        if (!inHeading && count === 0) continue;
        matched.push(item.word);
        score += (inHeading ? (item.fuzzy ? 5 : 8) : 0) + Math.min(count, item.fuzzy ? 8 : 10);
        if (entry.pageLower.includes(item.word)) score += 3;
      }
      if (matched.length === prepared.items.length && matched.length > 0) {
        scored.push({ entry, score, matched });
      }
    }
    scored.sort((a, b) => b.score - a.score || a.entry.heading.localeCompare(b.entry.heading));
    return { list: scored.slice(0, 20), corrected: prepared.corrected };
  }

  function setActive(next: number): void {
    if (!results.length) {
      active = -1;
      return;
    }
    active = (next + results.length) % results.length;
    const nodes = list.querySelectorAll<HTMLAnchorElement>(".search-result");
    nodes.forEach((node, i) => {
      const on = i === active;
      node.classList.toggle("active", on);
      node.setAttribute("aria-current", on ? "true" : "false");
      if (on) node.scrollIntoView({ block: "nearest" });
    });
  }

  function correctionNote(corrected: Record<string, string>): string {
    const pairs = Object.keys(corrected).map(
      (term) => "“" + term + "” as “" + corrected[term] + "”",
    );
    if (!pairs.length) return "";
    return " · read " + pairs.slice(0, 2).join(", ");
  }

  function render(): void {
    const query = input.value.trim();
    if (!query) {
      results = [];
      active = -1;
      list.innerHTML = '<p class="search-empty">Type a command, a setting or a word.</p>';
      status.textContent = index ? index.length + " sections indexed" : "Loading";
      return;
    }
    const found = search(query);
    results = found.list;
    if (!results.length) {
      active = -1;
      list.innerHTML = '<p class="search-empty">No match for “' + escapeHtml(query) + "”.</p>";
      status.textContent = "No results";
      return;
    }
    list.innerHTML = results
      .map((result, i) => {
        const entry = result.entry;
        const href = entry.url + (entry.anchor ? "#" + entry.anchor : "");
        return (
          '<a class="search-result" href="' +
          escapeHtml(href) +
          '" data-index="' +
          i +
          '">' +
          '<span class="search-result-page">' +
          escapeHtml(entry.page) +
          "</span>" +
          '<span class="search-result-title">' +
          mark(entry.heading, result.matched) +
          "</span>" +
          '<span class="search-result-snippet">' +
          snippet(entry, result.matched) +
          "</span>" +
          "</a>"
        );
      })
      .join("");
    status.textContent =
      (results.length === 1 ? "1 result" : results.length + " results") +
      correctionNote(found.corrected);
    setActive(0);
  }

  function show(): void {
    if (!dialog) return;
    if (!dialog.open) dialog.showModal();
    input.focus();
    input.select();
    load().then(render);
  }

  const onOpen = (): void => show();
  const onClose = (): void => dialog.close();
  const onBackdrop = (event: MouseEvent): void => {
    if (event.target === dialog) dialog.close();
  };
  const onInput = (): void => render();
  const onListClick = (event: MouseEvent): void => {
    if (event.target instanceof Element && event.target.closest(".search-result")) {
      dialog.close();
    }
  };
  const onDialogKey = (event: KeyboardEvent): void => {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive(active + 1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive(active - 1);
    } else if (event.key === "Enter" && active >= 0) {
      event.preventDefault();
      const entry = results[active].entry;
      window.location.href = entry.url + (entry.anchor ? "#" + entry.anchor : "");
    }
  };
  const onKey = (event: KeyboardEvent): void => {
    const target = event.target;
    const typing =
      target instanceof HTMLElement &&
      (/^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName) || target.isContentEditable);
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (dialog.open) dialog.close();
      else show();
      return;
    }
    if (event.key === "/" && !typing && !event.ctrlKey && !event.metaKey && !event.altKey) {
      event.preventDefault();
      show();
    }
  };

  openButton.addEventListener("click", onOpen);
  closeButton.addEventListener("click", onClose);
  dialog.addEventListener("click", onBackdrop);
  input.addEventListener("input", onInput);
  list.addEventListener("click", onListClick);
  dialog.addEventListener("keydown", onDialogKey);
  document.addEventListener("keydown", onKey);

  return () => {
    openButton.removeEventListener("click", onOpen);
    closeButton.removeEventListener("click", onClose);
    dialog.removeEventListener("click", onBackdrop);
    input.removeEventListener("input", onInput);
    list.removeEventListener("click", onListClick);
    dialog.removeEventListener("keydown", onDialogKey);
    document.removeEventListener("keydown", onKey);
  };
}
