// In dev, the pages link to `installation.html`, while the dev server serves
// the route `/installation`. Send the first form to the second one. The built
// site has real `.html` files, so this hook never runs there.

interface RequestEvent {
  url: URL;
}

type Resolve = (event: RequestEvent) => Response | Promise<Response>;

export const handle = ({ event, resolve }: { event: RequestEvent; resolve: Resolve }) => {
  if (import.meta.env.DEV && event.url.pathname.endsWith(".html")) {
    const target = event.url.pathname.replace(/index\.html$/, "/").replace(/\.html$/, "");
    return new Response(null, {
      status: 307,
      headers: { location: `${target}${event.url.search}${event.url.hash}` },
    });
  }
  return resolve(event);
};
