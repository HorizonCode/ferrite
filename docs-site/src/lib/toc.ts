// Highlight the "On this page" entry of the section in view.
//
// The page shows the same list twice: the sticky one on the right and the
// inline one that narrow screens put above the article. Both get the mark.

export function initToc(): () => void {
  const links = new Map<string, HTMLAnchorElement[]>();
  for (const anchor of document.querySelectorAll<HTMLAnchorElement>(
    ".toc a[href^='#'], .toc-inline a[href^='#']",
  )) {
    const id = decodeURIComponent((anchor.getAttribute("href") ?? "").slice(1));
    const group = links.get(id) || [];
    group.push(anchor);
    links.set(id, group);
  }
  if (links.size === 0) return () => {};

  const headings = [
    ...document.querySelectorAll<HTMLElement>(".content h2[id], .content h3[id]"),
  ].filter((heading) => links.has(heading.id));
  if (headings.length === 0) return () => {};

  const topbar = document.querySelector<HTMLElement>(".topbar");
  // The side list has its own scrollbar on a long page.
  const sideList = document.querySelector<HTMLElement>(".toc");
  // Keep in sync with `scroll-padding-top` in style.css.
  const PADDING = 84;

  let current: string | null = null;
  // Set while the page glides to the entry named in the URL, so the entries it
  // passes on the way do not take the mark.
  let locked: string | null = null;
  let lockUntil = 0;

  /** Keep one entry visible inside the side list, without moving the page. */
  const revealInList = (anchors: HTMLAnchorElement[]): void => {
    if (!sideList) return;
    const box = sideList.getBoundingClientRect();
    const margin = 10;
    const first = sideList.querySelector("a");
    for (const anchor of anchors) {
      if (!sideList.contains(anchor)) continue;
      // The first entry sits below the title at the top of the list.
      if (anchor === first) {
        sideList.scrollTop = 0;
        continue;
      }
      const item = anchor.getBoundingClientRect();
      if (item.top < box.top + margin) {
        sideList.scrollTop -= box.top + margin - item.top;
      } else if (item.bottom > box.bottom - margin) {
        sideList.scrollTop += item.bottom - (box.bottom - margin);
      }
    }
  };

  const setActive = (id: string): void => {
    if (id === current) return;
    current = id;
    for (const [key, group] of links) {
      const on = key === id;
      for (const anchor of group) {
        anchor.classList.toggle("is-active", on);
        if (on) anchor.setAttribute("aria-current", "location");
        else anchor.removeAttribute("aria-current");
      }
    }
    revealInList(links.get(id) || []);
  };

  /** Where the page must stand to show one heading below the sticky header. */
  const scrollTarget = (element: HTMLElement): number => {
    const max = Math.max(0, document.documentElement.scrollHeight - window.innerHeight);
    const top = element.getBoundingClientRect().top + window.scrollY - PADDING;
    return Math.min(Math.max(0, top), max);
  };

  let frame = 0;
  const schedule = () => {
    if (frame) return;
    frame = window.requestAnimationFrame(() => {
      frame = 0;
      update();
    });
  };

  const update = (): void => {
    if (locked) {
      const heading = document.getElementById(locked);
      // Hold the mark until the page arrives, or until the wait runs out.
      if (heading && Math.abs(window.scrollY - scrollTarget(heading)) > 3) {
        if (performance.now() < lockUntil) return;
      }
      locked = null;
    }

    // A heading counts as current once it sits below the sticky header. The
    // margin is larger than `scroll-padding-top`, so a heading that a TOC click
    // just moved into place is marked at once.
    const offset = (topbar ? topbar.getBoundingClientRect().height : 0) + 48;
    let active = headings[0].id;
    for (const heading of headings) {
      if (heading.getBoundingClientRect().top <= offset) active = heading.id;
      else break;
    }
    // The last heading may never reach the offset on a short final section.
    if (window.scrollY + window.innerHeight >= document.documentElement.scrollHeight - 4) {
      active = headings[headings.length - 1].id;
    }
    setActive(active);
  };

  /** Mark the entry of the URL now, and keep it while the page moves there. */
  const lockToHash = (): void => {
    const id = decodeURIComponent(location.hash.slice(1));
    if (!id || !links.has(id)) {
      locked = null;
      schedule();
      return;
    }
    locked = id;
    lockUntil = performance.now() + 1600;
    setActive(id);
  };

  const release = (): void => {
    locked = null;
    schedule();
  };

  const listen = (
    target: EventTarget,
    type: string,
    handler: EventListener,
    options?: AddEventListenerOptions,
  ): (() => void) => {
    target.addEventListener(type, handler, options);
    return () => target.removeEventListener(type, handler, options);
  };

  const stop = [
    listen(window, "scroll", schedule, { passive: true }),
    listen(window, "resize", schedule),
    // Back, forward and a click on a TOC entry change the URL at once; the
    // page then scrolls to the entry. Follow the URL, not the spaces between.
    listen(window, "hashchange", lockToHash),
    listen(window, "popstate", lockToHash),
    // A restored page is already in place, so read the position as it is.
    listen(window, "pageshow", schedule),
    // A wheel, a touch or a key means the visitor drives now: drop the lock.
    ...["wheel", "touchstart", "keydown"].map((type) =>
      listen(window, type, release, { passive: true }),
    ),
  ];

  if (location.hash) lockToHash();
  else update();

  return () => {
    for (const off of stop) off();
    window.cancelAnimationFrame(frame);
  };
}
