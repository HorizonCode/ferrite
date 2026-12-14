// Fade the article out before a link leads to another page of the docs, so
// the next page starts from a clean frame. style.css fades it in again.
(() => {
  "use strict";

  // Keep in sync with the `docs-out` duration in style.css.
  const LEAVE_MS = 120;
  let leaving = false;

  document.addEventListener("click", (event) => {
    if (leaving || event.defaultPrevented || event.button !== 0) return;
    if (event.metaKey || event.ctrlKey || event.shiftKey || event.altKey) return;
    if (!(event.target instanceof Element)) return;

    const link = event.target.closest("a[href]");
    if (!link || (link.target && link.target !== "_self") || link.hasAttribute("download")) return;

    const url = new URL(link.getAttribute("href"), location.href);
    if (url.origin !== location.origin) return;
    // A link to another spot on this page stays here; the browser scrolls.
    if (url.pathname === location.pathname && url.search === location.search) return;

    event.preventDefault();
    leaving = true;
    document.documentElement.classList.add("is-leaving");
    window.setTimeout(() => {
      location.href = url.href;
    }, LEAVE_MS);
  });

  // A page taken from the browser cache kept the class: show it again.
  window.addEventListener("pageshow", () => {
    leaving = false;
    document.documentElement.classList.remove("is-leaving");
  });
})();

// Highlight the "On this page" entry of the section in view.
//
// The build writes the same list twice: the sticky one on the right and the
// inline one that narrow screens show above the article. Both get the mark.
(() => {
  "use strict";

  const links = new Map();
  for (const anchor of document.querySelectorAll(".toc a[href^='#'], .toc-inline a[href^='#']")) {
    const id = decodeURIComponent(anchor.getAttribute("href").slice(1));
    const group = links.get(id) || [];
    group.push(anchor);
    links.set(id, group);
  }
  if (links.size === 0) return;

  const headings = [...document.querySelectorAll(".content h2[id], .content h3[id]")].filter(
    (heading) => links.has(heading.id),
  );
  if (headings.length === 0) return;

  const topbar = document.querySelector(".topbar");
  // The side list has its own scrollbar on a long page.
  const sideList = document.querySelector(".toc");
  // Keep in sync with `scroll-padding-top` in style.css.
  const PADDING = 84;

  let current = null;
  // Set while the page glides to the entry named in the URL, so the entries it
  // passes on the way do not take the mark.
  let locked = null;
  let lockUntil = 0;

  /** Keep one entry visible inside the side list, without moving the page. */
  const revealInList = (anchors) => {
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

  const setActive = (id) => {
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
  const scrollTarget = (element) => {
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

  const update = () => {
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
  const lockToHash = () => {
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

  window.addEventListener("scroll", schedule, { passive: true });
  window.addEventListener("resize", schedule);
  // Back, forward and a click on a TOC entry change the URL at once; the page
  // then scrolls to the entry. Follow the URL, not the spaces in between.
  window.addEventListener("hashchange", lockToHash);
  window.addEventListener("popstate", lockToHash);
  // A restored page is already in place, so read the position as it is.
  window.addEventListener("pageshow", schedule);
  // A wheel, a touch or a key means the visitor drives now: drop the lock.
  for (const type of ["wheel", "touchstart", "keydown"]) {
    window.addEventListener(
      type,
      () => {
        locked = null;
        schedule();
      },
      { passive: true },
    );
  }

  if (location.hash) lockToHash();
  else update();
})();
