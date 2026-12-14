// Files the site needs before Vite builds it: the shared images and the search
// index. Both land in `static/`, which the build copies as they are.

import { cp, mkdir, rm, writeFile } from "node:fs/promises";
import path from "node:path";
import { fileURLToPath } from "node:url";

import { buildSearchIndex } from "../src/lib/markdown.ts";

const siteDir = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "..");
const staticDir = path.join(siteDir, "static");
const assets = path.join(staticDir, "assets");

await rm(assets, { recursive: true, force: true });
await cp(path.join(siteDir, "..", "assets"), assets, {
  recursive: true,
  filter: (source) => !/\.(icns|ico)$/.test(source),
});

await mkdir(staticDir, { recursive: true });
await writeFile(path.join(staticDir, "search-index.json"), JSON.stringify(await buildSearchIndex()));

console.log("Prepared static assets and search index");
