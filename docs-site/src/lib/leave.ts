// Fade the article out before a link leads to another page of the docs, so the
// next page starts from a clean frame. style.css fades it in again.

// Keep in sync with the `docs-out` duration in style.css.
const LEAVE_MS = 120;

export function initLeave(): () => void {
  let leaving = false;

  const click = (event: MouseEvent): void => {
    if (leaving || event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    if (!(event.target instanceof Element)) return;

    const link = event.target.closest("a[href]");
    if (!(link instanceof HTMLAnchorElement)) return;
    if ((link.target && link.target !== "_self") || link.hasAttribute("download")) return;

    const url = new URL(link.href, location.href);
    if (url.origin !== location.origin) return;
    // A link to another spot on this page stays here; the browser scrolls.
    if (url.pathname === location.pathname && url.search === location.search) return;

    event.preventDefault();
    leaving = true;
    document.documentElement.classList.add("is-leaving");
    window.setTimeout(() => {
      location.href = url.href;
    }, LEAVE_MS);
  };

  // A page taken from the browser cache kept the class: show it again.
  const pageshow = (): void => {
    leaving = false;
    document.documentElement.classList.remove("is-leaving");
  };

  document.addEventListener("click", click);
  window.addEventListener("pageshow", pageshow);

  return () => {
    document.removeEventListener("click", click);
    window.removeEventListener("pageshow", pageshow);
    document.documentElement.classList.remove("is-leaving");
  };
}
