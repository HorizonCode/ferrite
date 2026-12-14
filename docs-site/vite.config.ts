import adapter from "@sveltejs/adapter-static";
import { sveltekit } from "@sveltejs/kit/vite";

export default {
  plugins: [
    sveltekit({
      // One HTML file per page: `installation.html`, `commands.html`, ...
      adapter: adapter({
        pages: "build",
        assets: "build",
        fallback: undefined,
        precompress: false,
        strict: true,
      }),
      // The site lives under /ferrite/ on GitHub Pages, so every path stays
      // relative to the page that loaded it.
      paths: { relative: true },
      prerender: {
        // Links between the pages end in `.html`. The adapter writes those
        // files itself, so a 404 for such a link is expected here.
        handleHttpError: ({ path, message }) => {
          if (path.endsWith(".html")) return;
          throw new Error(message);
        },
      },
    }),
  ],
};
