/* The manual's behaviour: which page shows, in which language and theme, the contents on narrow
   screens, the copy buttons and the search. Everything is in this one file; nothing is fetched. */
(function () {
  "use strict";
  var doc = document.documentElement;
  var data = JSON.parse(document.getElementById("manual-data").textContent);
  var store = null;
  try { store = window.localStorage; } catch (e) { store = null; }

  function lang() { return doc.getAttribute("data-lang") === "ko" ? "ko" : "en"; }
  function save(key, value) { try { if (store) { store.setItem(key, value); } } catch (e) { /* private mode */ } }

  function parseHash() {
    var raw = window.location.hash.replace(/^#/, "");
    var slash = raw.indexOf("/");
    var page = decodeURIComponent(slash < 0 ? raw : raw.slice(0, slash));
    var anchor = slash < 0 ? "" : decodeURIComponent(raw.slice(slash + 1));
    if (!data.titles.en.hasOwnProperty(page)) { page = data.first; anchor = ""; }
    return { page: page, anchor: anchor };
  }

  function show(scroll) {
    var at = parseHash();
    var l = lang();
    var articles = document.querySelectorAll("article.page");
    for (var i = 0; i < articles.length; i++) {
      var a = articles[i];
      a.hidden = !(a.getAttribute("data-page") === at.page && a.getAttribute("data-l") === l);
    }
    var links = document.querySelectorAll(".side a[data-page]");
    for (var j = 0; j < links.length; j++) {
      links[j].classList.toggle("on", links[j].getAttribute("data-page") === at.page);
    }
    document.title = data.titles[l][at.page] + " - " + data.site[l];
    var search = document.getElementById("search");
    search.setAttribute("placeholder", data.ui[l].search);
    if (!scroll) { return; }
    var target = at.anchor ? document.getElementById(l + "--" + at.page + "--" + at.anchor) : null;
    if (target) { target.scrollIntoView(); } else { window.scrollTo(0, 0); }
  }

  window.addEventListener("hashchange", function () {
    document.body.classList.remove("menu-open");
    show(true);
  });

  document.getElementById("lang").addEventListener("click", function () {
    var next = lang() === "ko" ? "en" : "ko";
    doc.setAttribute("data-lang", next);
    doc.lang = next;
    save("manual-lang", next);
    index = null;
    closeResults();
    show(true);
  });

  document.getElementById("theme").addEventListener("click", function () {
    var next = doc.getAttribute("data-theme") === "dark" ? "light" : "dark";
    doc.setAttribute("data-theme", next);
    save("manual-theme", next);
  });

  document.getElementById("menu").addEventListener("click", function () {
    document.body.classList.toggle("menu-open");
  });

  document.addEventListener("click", function (event) {
    var button = event.target.closest ? event.target.closest("button.copy") : null;
    if (!button) { return; }
    var code = button.parentNode.querySelector("pre code");
    var text = code ? code.textContent : "";
    var done = function () {
      button.classList.add("done");
      button.setAttribute("title", data.ui[lang()].copied);
      window.setTimeout(function () { button.classList.remove("done"); button.removeAttribute("title"); }, 1200);
    };
    if (navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(text).then(done, function () { copyByHand(text); done(); });
    } else {
      copyByHand(text);
      done();
    }
  });

  function copyByHand(text) {
    var area = document.createElement("textarea");
    area.value = text;
    area.setAttribute("readonly", "");
    area.style.position = "fixed";
    area.style.opacity = "0";
    document.body.appendChild(area);
    area.select();
    try { document.execCommand("copy"); } catch (e) { /* nothing more to try */ }
    document.body.removeChild(area);
  }

  /* The search: every page title, heading and declared name of the language shown, read from the
     page itself, so it holds what the manual holds. */
  var index = null;
  var results = document.getElementById("results");
  var input = document.getElementById("search");
  var chosen = -1;

  function buildIndex() {
    var l = lang();
    var out = [];
    var articles = document.querySelectorAll('article.page[data-l="' + l + '"]');
    for (var i = 0; i < articles.length; i++) {
      var page = articles[i].getAttribute("data-page");
      var title = data.titles[l][page];
      out.push({ page: page, anchor: "", text: title, where: "" });
      var marks = articles[i].querySelectorAll("h2[id], h3[id], .name-anchor[id]");
      for (var j = 0; j < marks.length; j++) {
        var id = marks[j].id;
        var anchor = id.slice((l + "--" + page + "--").length);
        var text = marks[j].classList.contains("name-anchor") ? anchor
          : marks[j].textContent.replace(/#$/, "").trim();
        out.push({ page: page, anchor: anchor, text: text, where: title });
      }
    }
    return out;
  }

  function closeResults() {
    results.hidden = true;
    while (results.firstChild) { results.removeChild(results.firstChild); }
    chosen = -1;
  }

  function search() {
    var query = input.value.trim().toLowerCase();
    closeResults();
    if (!query) { return; }
    if (!index) { index = buildIndex(); }
    var found = [];
    for (var i = 0; i < index.length; i++) {
      var text = index[i].text.toLowerCase();
      var at = text.indexOf(query);
      if (at >= 0) { found.push({ entry: index[i], rank: (text === query ? 0 : at === 0 ? 1 : 2) }); }
    }
    found.sort(function (a, b) { return a.rank - b.rank || a.entry.text.length - b.entry.text.length; });
    if (!found.length) {
      var none = document.createElement("div");
      none.className = "none";
      none.textContent = data.ui[lang()].no_results;
      results.appendChild(none);
    }
    for (var k = 0; k < found.length && k < 40; k++) {
      var entry = found[k].entry;
      var link = document.createElement("a");
      link.href = "#" + entry.page + (entry.anchor ? "/" + entry.anchor : "");
      link.textContent = entry.text;
      if (entry.where) {
        var small = document.createElement("small");
        small.textContent = entry.where;
        link.appendChild(small);
      }
      link.addEventListener("click", function () { input.value = ""; closeResults(); });
      results.appendChild(link);
    }
    results.hidden = false;
  }

  function move(step) {
    var links = results.querySelectorAll("a");
    if (!links.length) { return; }
    if (chosen >= 0 && links[chosen]) { links[chosen].classList.remove("on"); }
    chosen = (chosen + step + links.length) % links.length;
    links[chosen].classList.add("on");
    links[chosen].scrollIntoView({ block: "nearest" });
  }

  input.addEventListener("input", search);
  input.addEventListener("keydown", function (event) {
    if (event.key === "ArrowDown") { move(1); event.preventDefault(); }
    else if (event.key === "ArrowUp") { move(-1); event.preventDefault(); }
    else if (event.key === "Escape") { input.value = ""; closeResults(); input.blur(); }
    else if (event.key === "Enter") {
      var links = results.querySelectorAll("a");
      var link = links[chosen >= 0 ? chosen : 0];
      if (link) { window.location.hash = link.getAttribute("href"); input.value = ""; closeResults(); }
    }
  });
  document.addEventListener("keydown", function (event) {
    if (event.key === "/" && document.activeElement !== input) { input.focus(); event.preventDefault(); }
  });
  document.addEventListener("click", function (event) {
    if (!event.target.closest || !event.target.closest(".search")) { closeResults(); }
  });

  show(true);
})();
