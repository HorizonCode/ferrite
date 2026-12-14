import type { PageServerLoad } from "./$types";

import { renderPage } from "#lib/markdown.ts";
import { pageBySlug } from "#lib/pages.ts";

export const prerender = true;

export const load: PageServerLoad = async () => {
  const page = pageBySlug("index");
  if (!page) throw new Error("The overview page is missing from the page list");
  return renderPage(page);
};
