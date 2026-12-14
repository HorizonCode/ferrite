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
  let current = null;

  const update = () => {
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
    if (active === current) return;
    current = active;
    for (const [id, group] of links) {
      const on = id === active;
      for (const anchor of group) {
        anchor.classList.toggle("is-active", on);
        if (on) anchor.setAttribute("aria-current", "location");
        else anchor.removeAttribute("aria-current");
      }
    }
  };

  let frame = 0;
  const schedule = () => {
    if (frame) return;
    frame = window.requestAnimationFrame(() => {
      frame = 0;
      update();
    });
  };

  window.addEventListener("scroll", schedule, { passive: true });
  window.addEventListener("resize", schedule);
  update();
})();
