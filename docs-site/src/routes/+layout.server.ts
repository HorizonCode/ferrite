import type { LayoutServerLoad } from "./$types";

import { repoUrl } from "#lib/markdown.ts";

export const load: LayoutServerLoad = () => {
  return { repoUrl: repoUrl() ?? "https://github.com/HorizonCode/ferrite" };
};
