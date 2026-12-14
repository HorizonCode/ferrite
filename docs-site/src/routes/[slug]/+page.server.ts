import { error } from "@sveltejs/kit";

import type { EntryGenerator, PageServerLoad } from "./$types";

import { renderPage } from "#lib/markdown.ts";
import { pageBySlug, pages } from "#lib/pages.ts";

export const prerender = true;

/** The pages of the sidebar, one static file each. */
export const entries: EntryGenerator = () => {
  return pages.filter((page) => page.slug !== "index").map((page) => ({ slug: page.slug }));
};

export const load: PageServerLoad = async ({ params }) => {
  const page = pageBySlug(params.slug);
  if (!page) throw error(404, "Page not found");
  return renderPage(page);
};
