// Search over the built docs. The index is written by build.mjs and loaded
// when the dialog opens first, so the page load stays small.
//
// A query word that matches nothing is also tried against the words of the
// index, so a small typing mistake still finds the page.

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
  var words = null;
  var nearCache = new Map();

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

  /** Every word in the index, with how often it appears. */
  function vocabulary() {
    if (words) return words;
    words = new Map();
    index.forEach(function (entry) {
      entry.haystack.split(/[^a-z0-9_]+/).forEach(function (word) {
        if (word.length < 3) return;
        words.set(word, (words.get(word) || 0) + 1);
      });
    });
    return words;
  }

  /** Edit distance that also counts two swapped letters as one change. */
  function distance(a, b) {
    var grid = [];
    for (var i = 0; i <= a.length; i++) {
      grid[i] = [i];
    }
    for (var j = 0; j <= b.length; j++) {
      grid[0][j] = j;
    }
    for (i = 1; i <= a.length; i++) {
      for (j = 1; j <= b.length; j++) {
        var cost = a[i - 1] === b[j - 1] ? 0 : 1;
        grid[i][j] = Math.min(
          grid[i - 1][j] + 1,
          grid[i][j - 1] + 1,
          grid[i - 1][j - 1] + cost,
        );
        if (
          i > 1 &&
          j > 1 &&
          a[i - 1] === b[j - 2] &&
          a[i - 2] === b[j - 1]
        ) {
          grid[i][j] = Math.min(grid[i][j], grid[i - 2][j - 2] + 1);
        }
      }
    }
    return grid[a.length][b.length];
  }

  /** Index words close to a word that found nothing. Short words are left alone. */
  function neighbors(term) {
    if (nearCache.has(term)) return nearCache.get(term);
    var limit = term.length >= 6 ? 2 : term.length >= 3 ? 1 : 0;
    var found = [];
    if (limit > 0) {
      vocabulary().forEach(function (count, word) {
        if (word[0] !== term[0]) return;
        if (Math.abs(word.length - term.length) > limit) return;
        var d = distance(term, word);
        if (d > 0 && d <= limit) found.push({ word: word, d: d, count: count });
      });
      found.sort(function (a, b) {
        return a.d - b.d || b.count - a.count;
      });
      found = found.slice(0, 3).map(function (item) {
        return item.word;
      });
    }
    nearCache.set(term, found);
    return found;
  }

  function occurrences(haystack, term) {
    return haystack.split(term).length - 1;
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
      var found = lower.indexOf(term.toLowerCase());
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

  function exists(term) {
    return index.some(function (entry) {
      return entry.haystack.indexOf(term) >= 0;
    });
  }

  /**
   * One word per query term. A term that appears nowhere in the index is read as
   * its nearest word once, so the same word is used for every result.
   */
  function plan(terms) {
    var corrected = {};
    var items = terms.map(function (term) {
      if (exists(term)) return { word: term, fuzzy: false };
      var near = neighbors(term);
      if (!near.length) return { word: null, fuzzy: false };
      corrected[term] = near[0];
      return { word: near[0], fuzzy: true };
    });
    return { items: items, corrected: corrected };
  }

  function search(query) {
    var terms = termsOf(query);
    if (!terms.length || !index) return { list: [], corrected: {} };
    var prepared = plan(terms);
    var scored = [];
    index.forEach(function (entry) {
      var score = 0;
      var matched = [];
      for (var i = 0; i < prepared.items.length; i++) {
        var item = prepared.items[i];
        if (!item.word) return;
        var inHeading = entry.headingLower.indexOf(item.word) >= 0;
        var count = occurrences(entry.haystack, item.word);
        if (!inHeading && count === 0) return;
        matched.push(item.word);
        score +=
          (inHeading ? (item.fuzzy ? 5 : 8) : 0) +
          Math.min(count, item.fuzzy ? 8 : 10);
        if (entry.pageLower.indexOf(item.word) >= 0) score += 3;
      }
      scored.push({ entry: entry, score: score, matched: matched });
    });
    scored.sort(function (a, b) {
      return b.score - a.score || a.entry.heading.localeCompare(b.entry.heading);
    });
    return {
      list: scored.slice(0, 20),
      corrected: prepared.corrected,
    };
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

  function correctionNote(corrected) {
    var pairs = Object.keys(corrected).map(function (term) {
      return "“" + term + "” as “" + corrected[term] + "”";
    });
    if (!pairs.length) return "";
    return " · read " + pairs.slice(0, 2).join(", ");
  }

  function render() {
    var query = input.value.trim();
    if (!query) {
      results = [];
      active = -1;
      list.innerHTML = '<p class="search-empty">Type a command, a setting or a word.</p>';
      status.textContent = index ? index.length + " sections indexed" : "Loading";
      return;
    }
    var found = search(query);
    results = found.list;
    if (!results.length) {
      active = -1;
      list.innerHTML =
        '<p class="search-empty">No match for “' + escapeHtml(query) + '”.</p>';
      status.textContent = "No results";
      return;
    }
    list.innerHTML = results
      .map(function (result, i) {
        var entry = result.entry;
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
          mark(entry.heading, result.matched) +
          "</span>" +
          '<span class="search-result-snippet">' +
          snippet(entry, result.matched) +
          "</span>" +
          "</a>"
        );
      })
      .join("");
    status.textContent =
      (results.length === 1 ? "1 result" : results.length + " results") +
      correctionNote(found.corrected);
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
      var entry = results[active].entry;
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
