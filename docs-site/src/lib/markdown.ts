// Turn one Markdown file of the repository into the HTML of one docs page.
//
// Links between the pages are rewritten, links to other repository files point
// at GitHub, and each heading gets an id, so the table of contents works.

import { execFileSync } from "node:child_process";
import { readFile } from "node:fs/promises";
import path from "node:path";

import { marked } from "marked";

import { pages } from "./pages.ts";
import type { DocPage } from "./pages.ts";

// The repository root. The build runs from `docs-site/`, and the prerender
// step does not keep the path of this file, so take the working directory.
const base = process.cwd();
export const root = path.basename(base) === "docs-site" ? path.dirname(base) : base;

const pageByPath = new Map<string, string>(pages.map((page) => [page.file, `${page.slug}.html`]));

/** One entry of the "On this page" list. */
export interface TocItem {
  level: string;
  id: string;
  text: string;
}

/** One section of one page, for the search dialog. */
export interface SearchEntry {
  page: string;
  url: string;
  anchor: string;
  heading: string;
  text: string;
}

/** One page, ready to render. */
export interface RenderedPage {
  slug: string;
  file: string;
  title: string;
  body: string;
  toc: TocItem[];
}

/** Repository URL, used for links to files that are not published pages. */
export function repoUrl(): string | null {
  try {
    const remote = execFileSync("git", ["remote", "get-url", "origin"], {
      cwd: root,
      encoding: "utf8",
    }).trim();
    const match = remote.match(/github\.com[:/]([^/]+)\/(.+?)(?:\.git)?$/);
    return match ? `https://github.com/${match[1]}/${match[2].replace(/\.git$/, "")}` : null;
  } catch {
    return null;
  }
}

export function escapeHtml(value: string): string {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

/** Rewrite one link from a Markdown file into a site or GitHub link. */
function resolveLink(sourceFile: string, href: string, github: string): string {
  if (/^(https?:|mailto:|\/|#)/i.test(href)) return href;
  const [beforeHash, ...rest] = href.split("#");
  const hash = rest.length > 0 ? `#${rest.join("#")}` : "";
  if (beforeHash === "") return href;
  const resolved = path.posix.normalize(
    path.posix.join(path.posix.dirname(sourceFile), beforeHash),
  );
  const page = pageByPath.get(resolved);
  if (page) return `${page}${hash}`;
  if (resolved.startsWith("..")) return href;
  return `${github}/blob/main/${resolved}${hash}`;
}

/** Give each heading a slug id, so in-page links keep working. */
function addHeadingIds(html: string): string {
  return html.replace(/<h([2-4])>(.*?)<\/h\1>/gs, (whole: string, level: string, inner: string) => {
    const id = inner
      .replace(/<[^>]+>/g, "")
      .replace(/[^\p{L}\p{N}\s-]/gu, "")
      .trim()
      .toLowerCase()
      .replace(/\s+/g, "-");
    return id ? `<h${level} id="${id}">${inner}</h${level}>` : whole;
  });
}

/** "On this page": the h2 and h3 headings of one page. */
function tocItems(html: string): TocItem[] {
  const items: TocItem[] = [
    ...html.matchAll(/<h([23]) id="([^"]+)">([\s\S]*?)<\/h\1>/g),
  ].map(([, level, id, inner]) => ({
    level,
    id,
    text: inner
      .replace(/<[^>]+>/g, "")
      .replaceAll("&amp;", "&")
      .trim(),
  }));
  return items.length < 2 ? [] : items;
}

/** Plain text of one HTML fragment, for the search index. */
function stripHtml(html: string): string {
  return html
    .replace(/<(script|style)[\s\S]*?<\/\1>/gi, " ")
    .replace(/<[^>]+>/g, " ")
    .replace(/&nbsp;/g, " ")
    .replace(/&lt;/g, "<")
    .replace(/&gt;/g, ">")
    .replace(/&quot;/g, '"')
    .replace(/&#39;|&apos;/g, "'")
    .replace(/&amp;/g, "&")
    .replace(/\s+/g, " ")
    .trim();
}

/** One search entry per section of a page, plus the text above the first heading. */
function searchEntries(page: DocPage, html: string): SearchEntry[] {
  const marks = [...html.matchAll(/<h([1-4]) id="([^"]+)">([\s\S]*?)<\/h\1>/g)];
  const entries: SearchEntry[] = [];
  if (marks.length === 0) {
    const text = stripHtml(html).slice(0, 4000);
    if (text) {
      entries.push({
        page: page.label,
        url: `${page.slug}.html`,
        anchor: "",
        heading: page.label,
        text,
      });
    }
    return entries;
  }
  const intro = stripHtml(
    html.slice(0, marks[0].index).replace(/<h1>[\s\S]*?<\/h1>/, " "),
  ).slice(0, 4000);
  if (intro) {
    entries.push({
      page: page.label,
      url: `${page.slug}.html`,
      anchor: "",
      heading: page.label,
      text: intro,
    });
  }
  marks.forEach((mark, i) => {
    const start = (mark.index ?? 0) + mark[0].length;
    const end = i + 1 < marks.length ? (marks[i + 1].index ?? html.length) : html.length;
    entries.push({
      page: page.label,
      url: `${page.slug}.html`,
      anchor: mark[2],
      heading: stripHtml(mark[3]),
      text: stripHtml(html.slice(start, end)).slice(0, 4000),
    });
  });
  return entries;
}

/** The HTML, title and table of contents of one page. */
export async function renderPage(page: DocPage): Promise<RenderedPage> {
  const github = repoUrl() ?? "https://github.com/HorizonCode/ferrite";
  const source = await readFile(path.join(root, page.file), "utf8");
  const heading = source.match(/^#\s+(.+)$/m);
  const title = heading
    ? `${heading[1].replace(/[`*_]/g, "")} · Ferrite docs`
    : `${page.label} · Ferrite docs`;

  let body = marked.parse(source, { gfm: true, async: false }) as string;
  // The logo has a light and a dark version; two images follow the site theme
  // instead of the system preference.
  body = body.replace(/<picture>[\s\S]*?<\/picture>/, (block: string) => {
    const light =
      block.match(/srcset="([^"]*light[^"]*)"/)?.[1] ?? "assets/ferrite-logo-light.svg";
    const dark = block.match(/srcset="([^"]*dark[^"]*)"/)?.[1] ?? "assets/ferrite-logo-dark.svg";
    return `<img class="logo logo-light" src="${light}" width="320" alt="Ferrite"><img class="logo logo-dark" src="${dark}" width="320" alt="Ferrite">`;
  });
  body = body.replace(/href="([^"]+)"/g, (whole: string, href: string) => {
    const resolved = resolveLink(page.file, href, github);
    return resolved === href ? whole : `href="${resolved}"`;
  });
  body = body
    .replace(/<table>/g, '<div class="table-wrap"><table>')
    .replace(/<\/table>/g, "</table></div>");
  body = addHeadingIds(body);

  return {
    slug: page.slug,
    file: page.file,
    title,
    body,
    toc: tocItems(body),
  };
}

/** Every section of every page, for the search dialog. */
export async function buildSearchIndex(): Promise<SearchEntry[]> {
  const index: SearchEntry[] = [];
  for (const page of pages) {
    const { body } = await renderPage(page);
    index.push(...searchEntries(page, body));
  }
  return index;
}
