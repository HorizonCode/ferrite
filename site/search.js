// Search over the built docs. The index is written by build.mjs and loaded
// when the dialog opens first, so the page load stays small.

(function () {
  var dialog = document.getElementById("search-dialog");
  if (!dialog) return;

  var input = document.getElementById("search-input");
  var list = document.getElementById("search-results");
  var status = document.getElementById("search-status");
  var openButton = document.getElementById("search-open");
  var closeButton = document.getElementById("search-close");

  var index = null;
  var loading = null;
  var results = [];
  var active = -1;

  function load() {
    if (index) return Promise.resolve(index);
    if (!loading) {
      loading = fetch("search-index.json")
        .then(function (response) {
          return response.ok ? response.json() : [];
        })
        .then(function (data) {
          index = data.map(function (entry) {
            entry.headingLower = entry.heading.toLowerCase();
            entry.pageLower = entry.page.toLowerCase();
            entry.haystack = (
              entry.heading +
              " " +
              entry.page +
              " " +
              entry.anchor +
              " " +
              entry.text
            ).toLowerCase();
            return entry;
          });
          return index;
        })
        .catch(function () {
          index = [];
          return index;
        });
    }
    return loading;
  }

  function escapeHtml(value) {
    return value
      .replaceAll("&", "&amp;")
      .replaceAll("<", "&lt;")
      .replaceAll(">", "&gt;")
      .replaceAll('"', "&quot;");
  }

  function escapeRegExp(value) {
    return value.replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
  }

  function mark(value, terms) {
    if (!terms.length) return escapeHtml(value);
    var pattern = new RegExp("(" + terms.map(escapeRegExp).join("|") + ")", "gi");
    var out = "";
    var last = 0;
    value.replace(pattern, function (match, _group, offset) {
      out += escapeHtml(value.slice(last, offset)) + "<mark>" + escapeHtml(match) + "</mark>";
      last = offset + match.length;
      return match;
    });
    return out + escapeHtml(value.slice(last));
  }

  function snippet(entry, terms) {
    var text = entry.text;
    var lower = text.toLowerCase();
    var at = -1;
    terms.forEach(function (term) {
      var found = lower.indexOf(term);
      if (found >= 0 && (at < 0 || found < at)) at = found;
    });
    if (at < 0) at = 0;
    var start = Math.max(0, at - 48);
    var end = Math.min(text.length, at + 110);
    var slice =
      (start > 0 ? "… " : "") + text.slice(start, end) + (end < text.length ? " …" : "");
    return mark(slice, terms);
  }

  function termsOf(query) {
    return query.toLowerCase().split(/\s+/).filter(Boolean);
  }

  function search(query) {
    var terms = termsOf(query);
    if (!terms.length || !index) return [];
    var scored = [];
    index.forEach(function (entry) {
      var score = 0;
      for (var i = 0; i < terms.length; i++) {
        var term = terms[i];
        var inHeading = entry.headingLower.indexOf(term) >= 0;
        var count = entry.haystack.split(term).length - 1;
        if (!inHeading && count === 0) return;
        score += (inHeading ? 8 : 0) + Math.min(count, 10);
        if (entry.pageLower.indexOf(term) >= 0) score += 3;
      }
      scored.push({ entry: entry, score: score });
    });
    scored.sort(function (a, b) {
      return b.score - a.score || a.entry.heading.localeCompare(b.entry.heading);
    });
    return scored.slice(0, 20).map(function (item) {
      return item.entry;
    });
  }

  function setActive(next) {
    if (!results.length) {
      active = -1;
      return;
    }
    active = (next + results.length) % results.length;
    var nodes = list.querySelectorAll(".search-result");
    nodes.forEach(function (node, i) {
      var on = i === active;
      node.classList.toggle("active", on);
      node.setAttribute("aria-current", on ? "true" : "false");
      if (on) node.scrollIntoView({ block: "nearest" });
    });
  }

  function render() {
    var query = input.value.trim();
    var terms = termsOf(query);
    if (!query) {
      results = [];
      active = -1;
      list.innerHTML = '<p class="search-empty">Type a command, a setting or a word.</p>';
      status.textContent = index ? index.length + " sections indexed" : "Loading";
      return;
    }
    results = search(query);
    if (!results.length) {
      active = -1;
      list.innerHTML =
        '<p class="search-empty">No match for “' + escapeHtml(query) + '”.</p>';
      status.textContent = "No results";
      return;
    }
    list.innerHTML = results
      .map(function (entry, i) {
        var href = entry.url + (entry.anchor ? "#" + entry.anchor : "");
        return (
          '<a class="search-result" href="' +
          escapeHtml(href) +
          '" data-index="' +
          i +
          '">' +
          '<span class="search-result-page">' +
          escapeHtml(entry.page) +
          "</span>" +
          '<span class="search-result-title">' +
          mark(entry.heading, terms) +
          "</span>" +
          '<span class="search-result-snippet">' +
          snippet(entry, terms) +
          "</span>" +
          "</a>"
        );
      })
      .join("");
    status.textContent =
      results.length === 1 ? "1 result" : results.length + " results";
    setActive(0);
  }

  function show() {
    if (!dialog.open) dialog.showModal();
    input.focus();
    input.select();
    load().then(render);
  }

  openButton.addEventListener("click", show);
  closeButton.addEventListener("click", function () {
    dialog.close();
  });
  dialog.addEventListener("click", function (event) {
    if (event.target === dialog) dialog.close();
  });
  input.addEventListener("input", render);
  list.addEventListener("click", function (event) {
    var link = event.target.closest(".search-result");
    if (link) dialog.close();
  });

  dialog.addEventListener("keydown", function (event) {
    if (event.key === "ArrowDown") {
      event.preventDefault();
      setActive(active + 1);
    } else if (event.key === "ArrowUp") {
      event.preventDefault();
      setActive(active - 1);
    } else if (event.key === "Enter" && active >= 0) {
      event.preventDefault();
      var entry = results[active];
      window.location.href = entry.url + (entry.anchor ? "#" + entry.anchor : "");
    }
  });

  document.addEventListener("keydown", function (event) {
    var target = event.target;
    var typing =
      target instanceof HTMLElement &&
      (/^(INPUT|TEXTAREA|SELECT)$/.test(target.tagName) || target.isContentEditable);
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "k") {
      event.preventDefault();
      if (dialog.open) dialog.close();
      else show();
      return;
    }
    if (event.key === "/" && !typing && !event.ctrlKey && !event.metaKey && !event.altKey) {
      event.preventDefault();
      show();
    }
  });
})();
