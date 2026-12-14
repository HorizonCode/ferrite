// Build the documentation site for GitHub Pages.
//
// Each Markdown page in the repository becomes one HTML file in `site/dist`.
// Links between the pages are rewritten, links to other repository files point
// at GitHub, and every page shares one layout with the sidebar navigation, a
// table of contents and a light/dark theme switcher.

import { execFileSync } from "node:child_process";
import { cp, mkdir, readFile, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { marked } from "marked";

const siteDir = path.dirname(fileURLToPath(import.meta.url));
const root = path.resolve(siteDir, "..");
const outDir = path.join(siteDir, "dist");

// One entry per published page, in sidebar order.
const pages = [
  { slug: "index", file: "README.md", label: "Overview", section: "Start here" },
  {
    slug: "installation",
    file: "INSTALLATION.md",
    label: "Install",
    section: "Start here",
  },
  {
    slug: "features",
    file: "docs/features.md",
    label: "All features",
    section: "Start here",
  },
  {
    slug: "migration",
    file: "docs/migration.md",
    label: "Migrating from PM2",
    section: "Start here",
  },
  { slug: "commands", file: "docs/commands.md", label: "Commands", section: "Reference" },
  {
    slug: "ecosystem",
    file: "docs/ecosystem.md",
    label: "Ecosystem files",
    section: "Reference",
  },
  { slug: "containers", file: "docs/containers.md", label: "Containers", section: "Reference" },
  { slug: "modules", file: "docs/modules.md", label: "Modules", section: "Reference" },
  { slug: "clients", file: "docs/clients.md", label: "Clients", section: "Reference" },
  { slug: "deploy", file: "docs/deploy.md", label: "Deploy", section: "Reference" },
  {
    slug: "architecture",
    file: "docs/architecture.md",
    label: "Architecture",
    section: "Internals",
  },
  { slug: "ipc", file: "docs/ipc.md", label: "IPC protocol", section: "Internals" },
  {
    slug: "compatibility",
    file: "COMPATIBILITY.md",
    label: "PM2 compatibility",
    section: "Internals",
  },
];

const pageByFile = new Map(pages.map((page) => [page.file, `${page.slug}.html`]));

/** Repository URL, used for links to files that are not published pages. */
function gitRepoUrl() {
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

const repoUrl = gitRepoUrl() ?? "https://github.com/HorizonCode/ferrite";

function escapeHtml(value) {
  return value
    .replaceAll("&", "&amp;")
    .replaceAll("<", "&lt;")
    .replaceAll(">", "&gt;")
    .replaceAll('"', "&quot;");
}

/** Rewrite one link from a Markdown file into a site or GitHub link. */
function resolveLink(sourceFile, href) {
  if (/^(https?:|mailto:|\/|#)/i.test(href)) return href;
  const [beforeHash, ...rest] = href.split("#");
  const hash = rest.length > 0 ? `#${rest.join("#")}` : "";
  if (beforeHash === "") return href;
  const resolved = path.posix.normalize(
    path.posix.join(path.posix.dirname(sourceFile), beforeHash),
  );
  const page = pageByFile.get(resolved);
  if (page) return `${page}${hash}`;
  if (resolved.startsWith("..")) return href;
  return `${repoUrl}/blob/main/${resolved}${hash}`;
}

/** Give each heading a slug id, so in-page links keep working. */
function addHeadingIds(html) {
  return html.replace(/<h([2-4])>(.*?)<\/h\1>/gs, (whole, level, inner) => {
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
function buildToc(html) {
  const items = [...html.matchAll(/<h([23]) id="([^"]+)">([\s\S]*?)<\/h\1>/g)].map(
    ([, level, id, inner]) => ({
      level,
      id,
      text: inner.replace(/<[^>]+>/g, "").replaceAll("&amp;", "&").trim(),
    }),
  );
  if (items.length < 2) return { side: "", inline: "" };
  const links = items
    .map(
      (item) =>
        `<li class="toc-level-${item.level}"><a href="#${item.id}">${escapeHtml(item.text)}</a></li>`,
    )
    .join("\n          ");
  return {
    side: `<nav class="toc" aria-label="On this page">
        <p class="toc-title">On this page</p>
        <ul>
          ${links}
        </ul>
      </nav>`,
    // Narrow screens put the same list above the article.
    inline: `<details class="toc-inline">
        <summary>On this page</summary>
        <ul>
          ${links}
        </ul>
      </details>`,
  };
}

/** Plain text of one HTML fragment, for the search index. */
function stripHtml(html) {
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
function searchEntries(page, html) {
  const marks = [...html.matchAll(/<h([1-4]) id="([^"]+)">([\s\S]*?)<\/h\1>/g)];
  const entries = [];
  if (marks.length === 0) {
    const text = stripHtml(html).slice(0, 4000);
    if (text) entries.push({ page: page.label, url: `${page.slug}.html`, anchor: "", heading: page.label, text });
    return entries;
  }
  const intro = stripHtml(
    html.slice(0, marks[0].index).replace(/<h1>[\s\S]*?<\/h1>/, " "),
  ).slice(0, 4000);
  if (intro) {
    entries.push({ page: page.label, url: `${page.slug}.html`, anchor: "", heading: page.label, text: intro });
  }
  marks.forEach((mark, i) => {
    const start = mark.index + mark[0].length;
    const end = i + 1 < marks.length ? marks[i + 1].index : html.length;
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

const searchMarkup = `<button id="search-open" class="search-open" type="button" aria-label="Search the docs" aria-haspopup="dialog">
        <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="m20.5 20.5-4.2-4.2"/></svg>
        <span class="search-label">Search</span>
        <kbd>/</kbd>
      </button>`;

const searchDialog = `<dialog id="search-dialog" class="search-dialog" aria-label="Search the docs">
    <div class="search-field">
      <svg class="icon" viewBox="0 0 24 24" aria-hidden="true"><circle cx="11" cy="11" r="7"/><path d="m20.5 20.5-4.2-4.2"/></svg>
      <input id="search-input" type="text" placeholder="Search the docs" autocomplete="off" spellcheck="false" aria-controls="search-results" aria-describedby="search-status" aria-label="Search the docs">
      <button id="search-close" class="search-close" type="button" aria-label="Close search">Esc</button>
    </div>
    <p id="search-status" class="search-status" aria-live="polite"></p>
    <div id="search-results" class="search-results"></div>
    <p class="search-foot">Enter opens the first match. Up and Down move through the list.</p>
  </dialog>
  <script src="search.js" defer></script>`;

const themeScript = `(function () {
  var modes = ["system", "light", "dark"];
  var labels = { system: "System", light: "Light", dark: "Dark" };
  var key = "ferrite.theme";
  function stored() {
    try {
      var value = localStorage.getItem(key);
      if (value === "system" || value === "light" || value === "dark") return value;
    } catch (error) {}
    return "system";
  }
  function isDark(mode) {
    return mode === "dark" ||
      (mode === "system" && window.matchMedia("(prefers-color-scheme: dark)").matches);
  }
  function paint(mode) {
    document.documentElement.classList.toggle("dark", isDark(mode));
    var button = document.getElementById("theme-toggle");
    if (!button) return;
    button.dataset.mode = mode;
    button.title = "Theme: " + labels[mode];
    button.setAttribute("aria-label", "Theme: " + labels[mode] + ". Click to change theme.");
    var label = button.querySelector(".theme-label");
    if (label) label.textContent = labels[mode];
  }
  var mode = stored();
  paint(mode);
  document.addEventListener("DOMContentLoaded", function () {
    paint(mode);
    var button = document.getElementById("theme-toggle");
    if (!button) return;
    button.addEventListener("click", function () {
      mode = modes[(modes.indexOf(mode) + 1) % modes.length];
      try {
        localStorage.setItem(key, mode);
      } catch (error) {}
      paint(mode);
    });
  });
  window.matchMedia("(prefers-color-scheme: dark)").addEventListener("change", function () {
    if (stored() === "system") paint("system");
  });
})();`;

const themeButton = `<button id="theme-toggle" class="theme-toggle" type="button" data-mode="system" title="Theme: System" aria-label="Theme: System. Click to change theme.">
        <svg class="icon icon-system" viewBox="0 0 24 24" aria-hidden="true"><rect width="20" height="14" x="2" y="3" rx="2"/><line x1="8" x2="16" y1="21" y2="21"/><line x1="12" x2="12" y1="17" y2="21"/></svg>
        <svg class="icon icon-light" viewBox="0 0 24 24" aria-hidden="true"><circle cx="12" cy="12" r="4"/><path d="M12 2v2"/><path d="M12 20v2"/><path d="m4.93 4.93 1.41 1.41"/><path d="m17.66 17.66 1.41 1.41"/><path d="M2 12h2"/><path d="M20 12h2"/><path d="m6.34 17.66-1.41 1.41"/><path d="m19.07 4.93-1.41 1.41"/></svg>
        <svg class="icon icon-dark" viewBox="0 0 24 24" aria-hidden="true"><path d="M12 3a6 6 0 0 0 9 9 9 9 0 1 1-9-9Z"/></svg>
        <span class="theme-label">System</span>
      </button>`;

function shell({ page, title, body, toc }) {
  const sections = [...new Set(pages.map((entry) => entry.section))];
  const nav = sections
    .map((section) => {
      const links = pages
        .filter((entry) => entry.section === section)
        .map((entry) => {
          const active =
            entry.slug === page.slug ? ' class="active" aria-current="page"' : "";
          return `<li><a href="${entry.slug}.html"${active}>${escapeHtml(entry.label)}</a></li>`;
        })
        .join("\n            ");
      return `<div class="nav-section">
          <p class="nav-title">${escapeHtml(section)}</p>
          <ul>
            ${links}
          </ul>
        </div>`;
    })
    .join("\n        ");

  return `<!doctype html>
<html lang="en">
<head>
  <meta charset="utf-8">
  <meta name="viewport" content="width=device-width, initial-scale=1">
  <title>${escapeHtml(title)}</title>
  <meta name="theme-color" content="#e9e7e2" media="(prefers-color-scheme: light)">
  <meta name="theme-color" content="#111114" media="(prefers-color-scheme: dark)">
  <link rel="icon" href="assets/ferrite-icon-light.svg">
  <link rel="stylesheet" href="style.css">
  <script src="page.js" defer></script>
  <script>${themeScript}</script>
</head>
<body>
  <header class="topbar">
    <a class="brand" href="index.html">
      <img class="logo-light" src="assets/ferrite-icon-light.svg" alt="" width="24" height="24"><img class="logo-dark" src="assets/ferrite-icon-dark.svg" alt="" width="24" height="24">
      <span>Ferrite docs</span>
    </a>
    <div class="topbar-actions">
      <nav class="topnav">
        <a href="index.html">Overview</a>
        <a href="installation.html">Install</a>
        <a href="features.html">Features</a>
        <a href="commands.html">Commands</a>
        <a href="${repoUrl}" rel="noopener">GitHub</a>
      </nav>
      ${searchMarkup}
      ${themeButton}
    </div>
  </header>
  <div class="shell">
    <aside class="sidebar" aria-label="Documentation">
      <nav>
        ${nav}
      </nav>
    </aside>
    <main class="content">
      ${toc.inline}
${body}
      <footer class="page-footer">
        <a href="${repoUrl}/blob/main/${page.file}">Edit this page on GitHub</a>
      </footer>
    </main>
    <aside class="toc-side">
      ${toc.side}
    </aside>
  </div>
  ${searchDialog}
</body>
</html>
`;
}

await rm(outDir, { recursive: true, force: true });
await mkdir(outDir, { recursive: true });

const searchIndex = [];

for (const page of pages) {
  const source = await readFile(path.join(root, page.file), "utf8");
  const heading = source.match(/^#\s+(.+)$/m);
  const title = heading
    ? `${heading[1].replace(/[`*_]/g, "")} · Ferrite docs`
    : `${page.label} · Ferrite docs`;

  let body = marked.parse(source, { gfm: true });
  // The logo has a light and a dark version; two images follow the site theme
  // instead of the system preference.
  body = body.replace(/<picture>[\s\S]*?<\/picture>/, (block) => {
    const light = block.match(/srcset="([^"]*light[^"]*)"/)?.[1] ?? "assets/ferrite-logo-light.svg";
    const dark = block.match(/srcset="([^"]*dark[^"]*)"/)?.[1] ?? "assets/ferrite-logo-dark.svg";
    return `<img class="logo logo-light" src="${light}" width="320" alt="Ferrite"><img class="logo logo-dark" src="${dark}" width="320" alt="Ferrite">`;
  });
  body = body.replace(/href="([^"]+)"/g, (whole, href) => {
    const resolved = resolveLink(page.file, href);
    return resolved === href ? whole : `href="${resolved}"`;
  });
  body = body
    .replace(/<table>/g, '<div class="table-wrap"><table>')
    .replace(/<\/table>/g, "</table></div>");
  body = addHeadingIds(body);

  searchIndex.push(...searchEntries(page, body));

  await writeFile(
    path.join(outDir, `${page.slug}.html`),
    shell({ page, title, body, toc: buildToc(body) }),
  );
}

await cp(path.join(root, "assets"), path.join(outDir, "assets"), {
  recursive: true,
  filter: (source) => !/\.(icns|ico)$/.test(source),
});
await cp(path.join(siteDir, "style.css"), path.join(outDir, "style.css"));
await cp(path.join(siteDir, "search.js"), path.join(outDir, "search.js"));
await cp(path.join(siteDir, "page.js"), path.join(outDir, "page.js"));
await writeFile(path.join(outDir, "search-index.json"), JSON.stringify(searchIndex));
await writeFile(path.join(outDir, ".nojekyll"), "");

console.log(`Built ${pages.length} pages in ${path.relative(root, outDir)}`);
