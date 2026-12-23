// travsr ui (#1036): the host side of the extension's graph view.
//
// media/graph.js runs unchanged. In VS Code it talks to graph.ts through
// acquireVsCodeApi().postMessage and window "message" events; here this file
// plays graph.ts's part over HTTP, answering each message with the same
// payload graph.ts would post back. Loaded before graph.js so the API exists
// when graph.js asks for it.
"use strict";

(function () {
  const ui = window.TravsrUi;
  const pending = [];
  let ready = false;
  let saved;

  window.TRAVSR_INIT = { logoUri: "/assets/icon.png" };
  window.acquireVsCodeApi = function () {
    return {
      postMessage(msg) { if (ready) answerGraphMessage(msg); else pending.push(msg); },
      getState() { return saved; },
      setState(s) { saved = s; },
    };
  };

  // graph.ts -> webview. Same-window postMessage keeps graph.js's own listener
  // as the only consumer, exactly as in the webview.
  function post(msg) { window.postMessage(msg, location.origin); }

  function parseGraph(raw) {
    for (const text of [raw, ui.stripEnvelope(raw)]) {
      try { return JSON.parse(text); } catch (_) { /* try the next form */ }
    }
    return { nodes: [], edges: [] };
  }

  // The query the canvas is showing, re-run when the index changes.
  let lastQuery = null;

  // GraphPanel.query, over HTTP.
  async function query(m) {
    lastQuery = m;
    const mode = m.mode || "";
    const pathPrefix = m.path_prefix || "";
    document.title = mode === "overview"
      ? (pathPrefix ? "Travsr: " + pathPrefix : "Travsr: Repo Map")
      : m.kind_filter === "file" ? "Travsr: File Graph" : "Travsr: " + m.query;

    // Stats run beside the graph and never hold up the render, as in graph.ts.
    ui.tool("get_graph_stats").then((raw) => {
      const mm = /Nodes:\s*([\d,]+)/i.exec(ui.stripEnvelope(raw));
      const nodeCount = mm ? parseInt(mm[1].replace(/,/g, ""), 10) : 0;
      post({ command: "freshness", nodeCount, state: nodeCount > 0 ? "fresh" : "stale" });
    }, () => {});

    let data = { nodes: [], edges: [] };
    try {
      data = parseGraph(await ui.tool("get_graph_json", {
        query: m.query || "",
        direction: m.direction || "both",
        depth: String(m.depth || 2),
        kind_filter: m.kind_filter || "",
        mode,
        path_prefix: pathPrefix,
      }));
    } catch (_) {
      // An unreachable server is reported by the strip; the canvas shows empty.
    }
    const msg = { command: "render", data, query: m.query || "", mode, pathPrefix };
    if (m.reqId !== undefined) msg.reqId = m.reqId;
    post(msg);
  }

  // The browser's history keeps one entry per view graph.js reports, so Back
  // and Forward step through focus changes, drill-downs and searches, and the
  // address can be reloaded or shared.
  function viewUrl(q, focus) {
    const u = new URL(location.href);
    for (const k of ["q", "file", "prefix", "focus", "from", "to"]) u.searchParams.delete(k);
    if (q.mode === "overview") {
      if (q.path_prefix) u.searchParams.set("prefix", q.path_prefix);
      if (focus) u.searchParams.set("focus", focus);
    } else {
      u.searchParams.set(q.kind_filter === "file" ? "file" : "q", q.query);
    }
    return u.toString();
  }
  let recorded = false;
  function recordView(m) {
    // An execution path is not a query; its own address already names it.
    if (!lastQuery) { recorded = true; return; }
    const q = Object.assign({}, lastQuery);
    delete q.reqId;
    const url = viewUrl(q, m.focus);
    const state = { graphView: { q, nav: m.nav, focus: m.focus } };
    if (!recorded || url === location.href) history.replaceState(state, "", url);
    else history.pushState(state, "", url);
    recorded = true;
  }
  window.addEventListener("popstate", (e) => {
    const view = e.state && e.state.graphView;
    if (!view) { location.reload(); return; }
    const same = lastQuery && viewUrl(lastQuery) === viewUrl(view.q);
    post({ command: "restoreView", nav: view.nav, focus: view.focus, reselect: same });
    if (!same) query(view.q);
  });

  function openNew(path, params) {
    window.open(ui.withRepo(path, params), "_blank", "noopener");
  }

  function download(name, href) {
    const a = document.createElement("a");
    a.href = href;
    a.download = name;
    document.body.append(a);
    a.click();
    a.remove();
  }

  // Not `handle`: the extension's commands.ts calls a `handle` property, which
  // the indexer resolved by name to this function, making the extension
  // appear to depend on this crate (half of a cycle `travsr invariants`
  // reports). A name no other code uses keeps the graph honest.
  async function answerGraphMessage(m) {
    switch (m && m.command) {
      case "query":
        if (m.query || m.kind_filter === "file" || m.mode === "overview") await query(m);
        break;
      case "viewState":
        recordView(m);
        break;
      case "goToDefinition": {
        // The page has no editor of its own; hand the location to VS Code.
        const link = ui.editorLink(m.path, m.line);
        if (link) location.href = link;
        break;
      }
      case "showBlastRadius":
        if (m.path) openNew("/blast", { file: m.path });
        break;
      case "showDependencies":
        if (m.path) openNew("/dependencies", { file: m.path });
        break;
      case "exportDot":
        try { await navigator.clipboard.writeText(m.dot); } catch (_) {
          download("graph.dot", URL.createObjectURL(new Blob([m.dot], { type: "text/plain" })));
        }
        break;
      case "exportJson":
        download("graph.json", URL.createObjectURL(new Blob([m.json], { type: "application/json" })));
        break;
      case "exportPng":
        download("graph.png", m.dataUrl);
        break;
      case "requestPeek": {
        let lines;
        try {
          lines = (await ui.api("/api/source", { repo: ui.repo, path: m.path, line: m.line })).lines;
        } catch (_) {
          lines = [{ no: m.line, text: "// " + m.path + ":" + m.line }];
        }
        post({ command: "renderPeek", path: m.path, line: m.line, lines });
        break;
      }
      default:
        break;
    }
  }

  // The travsr.com palette on the canvas. graph.js sets its Cytoscape styles
  // in code, so the CSS theme cannot reach them; these rules are layered on
  // top: functions and calls take the site's orange (the legend in
  // graph.html says so), and file group boxes take its warm neutral instead
  // of the extension's dark green. Other kinds keep their legend colours.
  // Re-applied when the light/dark theme flips.
  function themeCanvas() {
    if (typeof cy === "undefined" || !cy.style) return;
    const css = getComputedStyle(document.body);
    const v = (name, fallback) => css.getPropertyValue(name).trim() || fallback;
    const accent = v("--tsr-accent", "#E08C30");
    const light = document.body.classList.contains("vscode-light");
    const rgb = light ? "207,106,10" : "224,140,48";
    cy.style()
      .selector('node[kind="function"], node[kind="method"], node[kind="constructor"]')
      .style({ "background-color": accent, "border-color": accent })
      .selector('edge[kind="calls"]')
      .style({
        "line-color": "rgba(" + rgb + ",0.30)",
        "target-arrow-color": "rgba(" + rgb + ",0.30)",
        "line-gradient-stop-colors": ["rgba(" + rgb + ",0.10)", "rgba(" + rgb + ",0.60)"],
      })
      // Labels in the site's text colour, outlined in its background, so they
      // read on either theme (graph.js outlines them near-black for dark).
      // The overview's nodes take their colours from the page tokens already.
      .selector("node[!ov], node[?root], node.lbl-keep, node:selected")
      .style({ color: v("--tsr-text", "#F0EBE6"), "text-outline-color": v("--tsr-bg", "#1A1A1A") })
      // Import counts between tiles and file groups: quieter lines, and the
      // count only once zoomed in far enough to read it.
      .selector("edge[wgt]")
      .style({
        opacity: 0.55, "min-zoomed-font-size": 9,
        color: v("--tsr-muted", "#9B9590"),
        // graph.js boxes the count in near-black, which showed as grey
        // squares strewn over the light canvas.
        "text-background-color": v("--tsr-bg", "#1A1A1A"),
      })
      .selector(":parent")
      .style({
        "background-color": light ? "#EDE8E3" : "#242424",
        // Solid: Cytoscape drops the alpha of an rgba() border colour, so the
        // site's 12% white rendered as full white.
        "border-color": light ? "#D9D0C8" : "#3A3836",
        color: v("--tsr-muted", "#9B9590"),
        "text-background-color": v("--tsr-bg", "#1A1A1A"),
      })
      .update();
  }
  new MutationObserver(themeCanvas).observe(document.body, { attributes: true, attributeFilter: ["class"] });

  // Suggestions under the search box (common.js), so a symbol can be picked
  // rather than typed in full. Picking one runs graph.js's own Enter search,
  // so the current direction and depth apply.
  (function () {
    const input = document.getElementById("searchInput");
    const wrap = document.getElementById("searchWrap");
    if (!input || !wrap) return;
    ui.suggest(input, {
      anchor: wrap,
      search: ui.suggestSymbols,
      onPick: () => input.dispatchEvent(new KeyboardEvent("keydown", { key: "Enter", bubbles: true })),
    });
  })();

  // GraphPanel.renderPath over HTTP: the path's steps as a graph of their own.
  async function showPath(from, to) {
    const title = from + " → " + to;
    document.title = "Travsr: " + title;
    let r;
    try {
      r = ui.parseExecutionPath(await ui.tool("get_execution_path", { source: from, sink: to }));
    } catch (_) {
      return;
    }
    const nodes = r.steps.map((s) => ({ id: s.sig, label: s.sig, kind: s.kind, path: s.path, package: "", score: 0, root: true }));
    const edges = nodes.slice(1).map((n, i) => ({ source: nodes[i].id, target: n.id, kind: "calls" }));
    post({ command: "render", data: { nodes, edges }, query: title });
    if (!nodes.length) {
      const b = document.getElementById("banner");
      if (b) {
        b.textContent = r.ambiguous
          ? "The " + r.ambiguous + " name matches more than one symbol; pick one on the Path page."
          : r.message || "No path found from " + from + " to " + to + ".";
        b.classList.add("show");
      }
    }
  }

  // Start once the repo is known: the extension opens the graph on the active
  // file or the repo map; here the URL says which (?q=symbol, ?file=path).
  async function start() {
    const row = await ui.init("/graph");
    themeCanvas();
    ui.api("/api/status", { repo: ui.repo }).then((s) => ui.setConnection(s.route), () => ui.setConnection(null));
    ready = true;
    if (!row || !row.indexed) {
      const b = document.getElementById("banner");
      if (b) {
        b.textContent = row ? "This repository is not indexed yet. Run travsr init in it." : "No indexed repository. Run travsr init in a repository.";
        b.classList.add("show");
      }
      return;
    }
    const p = new URLSearchParams(location.search);
    // ?from=&to= draws an execution path, as the extension's renderPath does:
    // the route's nodes chained by calls edges, all flagged root.
    const from = p.get("from");
    const to = p.get("to");
    if (from && to) {
      pending.splice(0);
      await showPath(from, to);
      ui.watch(() => showPath(from, to));
      return;
    }
    const q = p.get("q");
    const file = p.get("file");
    const initial = q
      ? { command: "query", query: q, direction: "both", depth: 2, kind_filter: "" }
      : file
        ? { command: "query", query: file, direction: "both", depth: 2, kind_filter: "file" }
        : { command: "query", query: "", direction: "both", depth: 2, kind_filter: "", mode: "overview", path_prefix: p.get("prefix") || "" };
    // A reload keeps the trail it had; a link names only the focused folder.
    const view = history.state && history.state.graphView;
    post({ command: "restoreView", nav: view ? view.nav : null, focus: view ? view.focus : p.get("focus") });
    // Anything graph.js asked for while the repo was loading goes first; the
    // initial view only if it asked for nothing.
    const queued = pending.splice(0);
    if (!queued.some((m) => m.command === "query")) await answerGraphMessage(initial);
    for (const m of queued) await answerGraphMessage(m);
    // Live refresh: redraw what is on the canvas from the new index. The
    // request id is dropped so graph.js accepts the render even though the
    // user issued no new query.
    ui.watch(() => {
      if (!lastQuery) return undefined;
      const again = Object.assign({}, lastQuery);
      delete again.reqId;
      return query(again);
    });
  }

  if (document.readyState === "loading") document.addEventListener("DOMContentLoaded", start);
  else start();
})();
