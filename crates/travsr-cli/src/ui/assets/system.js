"use strict";
(async function () {
  const ui = window.TravsrUi;
  await ui.init("/system");
  const $ = name => document.getElementById("system-" + name);
  const status = $("status"), detail = $("detail"), input = $("query"), mode = $("mode");
  const target = $("target"), repoSelect = $("repo"), output = $("output"), canvas = $("canvas");
  const tree = $("tree"), minimap = $("minimap");
  const state = { base: null, children: new Map(), connections: new Map(), pending: new Set(), selected: null, focus: null, generation: 0, search: null, path: null };
  let detailSequence = 0;
  let restoringHistory = false;
  const repoFor = key => ui.repos.find(r => r.root === key || r.name === key);
  const el = (tag, content, className) => {
    const node = document.createElement(tag);
    if (content != null) node.textContent = content;
    if (className) node.className = className;
    return node;
  };
  const button = (label, action) => {
    const node = el("button", label, "btn");
    node.type = "button"; node.onclick = action; return node;
  };
  const link = (label, path, args) => {
    const node = el("a", label, "btn");
    node.href = path + "?" + new URLSearchParams(args);
    return node;
  };
  const colors = () => {
    const css = getComputedStyle(document.body);
    return { text: css.getPropertyValue("--tsr-text").trim(), surface: css.getPropertyValue("--tsr-surface").trim(), muted: css.getPropertyValue("--tsr-muted").trim() };
  };
  const graph = cytoscape({ container: canvas, minZoom: .005, maxZoom: 3, wheelSensitivity: .18, hideEdgesOnViewport: true, textureOnViewport: true, style: [] });
  function styleGraph() {
    const c = colors();
    graph.style([
      { selector: "node", style: { label: "data(label)", shape: "round-rectangle", width: 155, height: 46, "background-color": c.surface, "border-color": "#8192a9", "border-width": 1.5, color: c.text, "font-size": 12, "text-valign": "center", "text-wrap": "ellipsis", "text-max-width": 140, "text-margin-y": 0 } },
      { selector: "node[kind = 'repository']", style: { "background-color": c.surface, "border-color": "#df983f", "border-width": 2, "font-weight": 600 } },
      { selector: "node[kind = 'pkg']", style: { "border-color": "#df983f" } },
      { selector: "node[kind = 'file']", style: { "border-color": "#6195d1" } },
      { selector: "node[kind = 'function'], node[kind = 'method']", style: { "border-color": "#20a78c" } },
      { selector: "node[!available][kind = 'repository']", style: { "border-style": "dashed", "border-color": "#a48add" } },
      { selector: ":parent", style: { "background-color": c.surface, "background-opacity": .65, "border-width": 1.5, "border-style": "dashed", "text-valign": "top", "text-margin-y": -7, padding: 28 } },
      { selector: "edge", style: { width: 1.6, "line-color": "#8192a9", "target-arrow-color": "#8192a9", "target-arrow-shape": "triangle", "curve-style": "bezier", opacity: .8 } },
      { selector: "edge[category = 'manifest']", style: { "line-color": "#df983f", "target-arrow-color": "#df983f", width: 2.4 } },
      { selector: "edge[category = 'compiler']", style: { "line-color": "#20a78c", "target-arrow-color": "#20a78c", width: 2 } },
      { selector: "edge[category = 'source']", style: { "line-color": "#a48add", "target-arrow-color": "#a48add", "line-style": "dashed" } },
      { selector: ":selected", style: { "border-width": 3, "border-color": "#df983f", "line-color": "#df983f", "target-arrow-color": "#df983f" } },
      { selector: ".dimmed", style: { opacity: .15 } },
      { selector: ".filtered", style: { display: "none" } }
    ]).update();
  }
  styleGraph();
  new MutationObserver(styleGraph).observe(document.body, { attributes: true, attributeFilter: ["class"] });
  for (const repo of ui.repos) repoSelect.add(new Option(repo.name, repo.root));
  function classify(edge) {
    if (edge.provenance === "manifest") return "manifest";
    if (["lsif", "scip"].includes(edge.provenance)) return "compiler";
    if (edge.provenance === "source") return "source";
    return "local";
  }
  function nodeId(parent, id) { return parent + "/" + id; }
  function expandable(node) { return ["repository", "pkg", "file"].includes(node.kind); }
  function graphData() {
    if (!state.base) return { nodes: [], edges: [] };
    const nodes = state.base.nodes.map(n => ({ ...n }));
    const edges = state.base.edges.map(e => ({ ...e }));
    const nodeIds = new Set(nodes.map(n => n.id));
    function addChildren(parent) {
      const group = state.children.get(parent.id);
      if (!group) return;
      for (const n of group.nodes) {
        const child = { ...n, id: nodeId(parent.id, n.id), parent: parent.id, repo: parent.repo, repository_id: parent.repository_id };
        if (nodeIds.has(child.id)) continue;
        nodeIds.add(child.id); nodes.push(child); addChildren(child);
      }
      for (const e of group.edges) edges.push({ ...e, source: nodeId(parent.id, e.source), target: nodeId(parent.id, e.target), aggregate: parent.kind === "repository", kind: parent.kind === "repository" ? "component dependency" : e.kind });
    }
    nodes.slice().forEach(addChildren);
    // Surface cross-repository occurrences at the most specific visible location.
    const locationNode = (location, allowSymbol) => {
      const candidates = nodes.filter(n => n.repo === location.repo && n.path === location.path);
      return (allowSymbol && candidates.find(n => n.line === (location.definition_line || location.line) && n.kind !== "file"))
        || candidates.find(n => n.kind === "file")
        || nodes.find(n => n.repo === location.repo && n.kind === "pkg" && (n.label === "(root)" ? !location.path.includes("/") : location.path.startsWith(n.label + "/")))
        || nodes.find(n => n.repo === location.repo && n.kind === "repository");
    };
    for (const connection of state.connections.values()) {
      for (const site of connection.sites) {
        const dest = site.target || site.candidate_definition;
        if (!dest) continue;
        const a = locationNode(site.source, !!site.source.definition_line), b = locationNode(dest, true);
        if (!a || !b || (a.kind === "repository" && b.kind === "repository")) continue;
        edges.push({ source: a.id, target: b.id, kind: site.kind, provenance: site.evidence, site });
      }
    }
    if (state.search) {
      const byId = new Map(nodes.map(n => [n.id, n]));
      for (const n of state.search.nodes) {
        const parent = nodes.find(p => p.kind === "repository" && p.repo === n.repo);
        if (!byId.has(n.id)) { const item = { ...n, ...(parent ? { parent: parent.id } : {}) }; nodes.push(item); byId.set(n.id, item); }
      }
      edges.push(...state.search.edges);
    }
    return { nodes, edges };
  }
  function render() {
    const { nodes, edges } = graphData();
    const ids = new Set(nodes.map(n => n.id));
    const seen = new Set();
    const desiredEdges = [];
    for (const e of edges) {
      if (!ids.has(e.source) || !ids.has(e.target)) continue;
      const key = "relationship-" + JSON.stringify([e.source, e.target, e.kind, e.provenance, e.evidence, e.site]);
      if (seen.has(key)) continue;
      seen.add(key);
      desiredEdges.push({ ...e, id: key, category: classify(e) });
    }
    const topologyChanged = graph.nodes().length !== nodes.length || nodes.some(n => !graph.getElementById(n.id).length);
    graph.batch(() => {
      graph.edges().filter(e => !seen.has(e.id())).remove();
      graph.nodes().filter(n => !ids.has(n.id())).remove();
      for (const n of nodes) {
        const existing = graph.getElementById(n.id);
        if (existing.length) existing.data(n);
        else graph.add({ data: n });
      }
      for (const e of desiredEdges) {
        const existing = graph.getElementById(e.id);
        if (existing.length) existing.data(e);
        else graph.add({ data: e });
      }
    });
    // Pack disconnected repositories separately from the dependency layers.
    if (topologyChanged && nodes.length && !state.children.size && !state.search) {
      const connected = graph.nodes().filter(n => n.degree() > 0);
      const isolated = graph.nodes().difference(connected).sort((a, b) => a.data("label").localeCompare(b.data("label")));
      const columns = Math.max(2, Math.min(5, Math.ceil(Math.sqrt(isolated.length * 1.7))));
      const width = columns * 200;
      if (connected.length) {
        connected.union(graph.edges()).layout({
          name: "breadthfirst", directed: true, fit: false, animate: false,
          boundingBox: { x1: 0, y1: 0, w: width, h: Math.max(180, Math.ceil(connected.length / columns) * 125) },
          spacingFactor: 1.2
        }).run();
      }
      const top = connected.length ? connected.boundingBox().y2 + 100 : 0;
      isolated.forEach((n, i) => n.position({ x: 100 + i % columns * 200, y: top + Math.floor(i / columns) * 100 }));
      graph.fit(undefined, 35);
    } else if (topologyChanged && graph.nodes().length) {
      const dense = nodes.length > 120 || desiredEdges.length > 400;
      graph.layout({ name: "cose", animate: false, randomize: true, padding: 40, nodeRepulsion: 5000, idealEdgeLength: 100, nodeOverlap: 10, componentSpacing: 65, numIter: dense ? 180 : 500 }).run();
    }
    filterGraph();
    renderTree();
    const partial = [state.base, state.search, ...state.children.values(), ...state.connections.values()].filter(Boolean).some(d => d.partial || d.truncated || d.truncated_by_budget);
    status.textContent = nodes.length ? nodes.length + " nodes · " + graph.edges().length + " relationships" + (partial ? " · Partial coverage" : "") : "No indexed repositories in this scope";
    if (!state.children.size && !state.search && nodes.length) {
      const disconnected = graph.nodes().filter(n => n.degree() === 0).length;
      status.textContent += " · " + disconnected + " disconnected";
    }
    const signals = state.search?.signals || [];
    if (signals.length) status.textContent += " · " + signals.join(" · ");
    if ([...state.connections.values()].some(c => c.error)) status.textContent += " · Some connection evidence could not be loaded";
    drawMinimap();
  }
  function fitSelection(id) {
    const node = graph.getElementById(id);
    if (!node.length) return;
    const nearby = node.union(node.descendants()).closedNeighborhood().filter("node");
    graph.fit(nearby.filter(n => !n.isParent()).union(node), 45);
  }
  function filterGraph() {
    const type = $("filter").value;
    graph.edges().toggleClass("filtered", false);
    graph.edges().forEach(e => e.toggleClass("filtered", !!type && e.data("category") !== type));
    graph.elements().removeClass("dimmed");
    if (state.path?.length) {
      let path = graph.collection();
      for (const id of state.path) {
        const n = graph.getElementById(id);
        path = path.union(n).union(n.ancestors());
      }
      const pathEdges = graph.edges().filter(e => state.path.some((id, i) => e.data("source") === id && e.data("target") === state.path[i + 1]));
      graph.elements().difference(path.union(pathEdges)).addClass("dimmed");
    } else if (state.focus) {
      const node = graph.getElementById(state.focus);
      const related = node.union(node.descendants()).closedNeighborhood().union(node.ancestors());
      graph.elements().difference(related).addClass("dimmed");
    }
  }
  function renderTree() {
    tree.replaceChildren();
    const query = $("repo-filter").value.toLowerCase();
    const roots = (state.base?.nodes || []).slice().sort((a, b) => a.label.localeCompare(b.label));
    $("count").textContent = roots.length;
    function row(node, parent) {
      const line = el("div", null, "tree-row");
      line.classList.toggle("active", state.selected === node.id);
      const opened = state.children.has(node.id);
      if (expandable(node)) {
        const toggle = button(state.pending.has(node.id) ? "…" : opened ? "−" : "+", () => expand(node));
        toggle.className = "tree-toggle"; toggle.setAttribute("aria-label", (opened ? "Collapse " : "Expand ") + node.label);
        toggle.disabled = state.pending.has(node.id);
        line.append(toggle);
      }
      const label = button(node.label + (node.available === false ? " · unavailable" : ""), () => selectNode(node));
      label.className = "tree-label"; line.append(label); parent.append(line);
      if (opened) {
        const branch = el("div", null, "tree-children");
        for (const child of state.children.get(node.id).nodes) row({ ...child, id: nodeId(node.id, child.id), repo: node.repo }, branch);
        if (!branch.childElementCount) branch.append(el("p", "No indexed children", "muted"));
        parent.append(branch);
      }
    }
    roots.filter(n => n.label.toLowerCase().includes(query)).forEach(n => row(n, tree));
  }
  async function expand(node) {
    if (state.pending.has(node.id)) return;
    if (state.children.has(node.id)) {
      for (const id of state.children.keys()) if (id === node.id || id.startsWith(node.id + "/")) state.children.delete(id);
      render(); selectNode(node); return;
    }
    const generation = state.generation;
    state.pending.add(node.id); renderTree(); status.textContent = "Loading " + node.label + "…";
    try {
      const args = { repo: node.repo, mode: "overview" };
      if (node.kind === "pkg") args.path_prefix = node.label === "(root)" ? "(root)" : node.label + "/";
      if (node.kind === "file") { args.mode = "file-symbols"; args.query = node.path; }
      const data = await ui.api("/api/system-graph", args);
      if (generation !== state.generation) return;
      if (!Array.isArray(data.nodes)) throw new Error("Graph data is unavailable");
      state.children.set(node.id, data);
      render(); selectNode(node);
      if (node.kind === "repository") {
        const related = state.base.edges.filter(e => e.source === node.id || e.target === node.id);
        let changed = false;
        await Promise.allSettled(related.map(async e => {
          if (!e.evidence) return;
          const key = JSON.stringify([e.evidence.source, e.evidence.target]);
          if (state.connections.has(key)) return;
          try {
            const connection = await ui.api("/api/system-connection", { source: e.evidence.source, target: e.evidence.target });
            if (generation === state.generation) { state.connections.set(key, connection); changed = true; }
          } catch (error) {
            if (generation === state.generation) { state.connections.set(key, { sites: [], partial: true, error: error.message }); changed = true; }
          }
        }));
        if (generation === state.generation && changed) render();
      }
    } catch (error) { if (generation === state.generation) status.textContent = "Unable to expand " + node.label + " · " + error.message; }
    finally { if (generation === state.generation) { state.pending.delete(node.id); renderTree(); } }
  }
  function appendLocation(parent, location, heading) {
    const repo = repoFor(location.repo), box = el("div", null, "location");
    if (heading) box.append(el("strong", heading));
    box.append(el("p", [location.caller ? location.caller + " → " + location.symbol : location.symbol, repo?.name || location.repo, location.path + (location.line ? ":" + location.line : "")].filter(Boolean).join(" · ")));
    if (repo && location.path) {
      const preview = el("pre"); preview.hidden = true;
      box.append(button("Source preview", async () => {
        preview.hidden = !preview.hidden;
        if (preview.hidden) return;
        preview.textContent = "Loading source…";
        try {
          const data = await ui.api("/api/source", { repo: repo.name, path: location.path, line: location.line || 1 });
          preview.replaceChildren(...data.lines.map(line => {
            const row = el("div", String(line.no).padStart(4) + "  " + line.text);
            if (line.no === location.line) row.style.background = "var(--tsr-accent-deep)";
            return row;
          }));
          if (data.index_matches_source === false) preview.prepend(el("div", "Source changed since indexing; line locations may be stale."));
        } catch (error) { preview.textContent = error.message; }
      }), preview);
    }
    parent.append(box);
  }
  function selectNode(node) {
    ++detailSequence; state.selected = node.id;
    if (!restoringHistory && history.state?.explorerSelection !== node.id) {
      const url = new URL(location.href);
      const repo = repoFor(node.repo);
      if (repo) url.searchParams.set("repo", repo.name);
      url.searchParams.set("selection", node.id);
      history.pushState({ explorerSelection: node.id }, "", url);
    }
    $("selection").textContent = node.kind;
    $("breadcrumb").textContent = "System / " + (repoFor(node.repo)?.name || node.repo) + (node.kind !== "repository" ? " / " + node.label : "");
    detail.replaceChildren(el("h3", node.label), el("p", node.kind + (node.file_count ? " · " + node.file_count + " indexed files" : "")));
    if (node.available === false) detail.append(el("p", "Index or manifest coverage is incomplete."));
    const actions = el("div", null, "detail-actions");
    if (expandable(node)) actions.append(button(state.children.has(node.id) ? "Collapse" : "Expand", () => expand(node)));
    actions.append(button(state.focus === node.id ? "Clear focus" : "Focus", () => { state.focus = state.focus === node.id ? null : node.id; filterGraph(); selectNode(node); if (state.focus) fitSelection(node.id); else graph.fit(undefined, 35); }));
    const repo = repoFor(node.repo);
    if (repo) {
      ui.selectRepo(repo.name);
      actions.append(link("Repository graph", "/graph", { repo: repo.name, ...(node.path ? { query: node.signature || node.label } : { mode: "overview" }) }), link("Index health", "/health", { repo: repo.name }));
      if (node.path) {
        actions.append(link("Dependencies", "/dependencies", { repo: repo.name, file: node.path }), link("Blast radius", "/blast", { repo: repo.name, file: node.path }));
        if (node.kind !== "file") actions.append(link("Callers", "/callers", { repo: repo.name, symbol: node.signature || node.label }), button("References", () => { mode.value = "find_references"; mode.onchange(); input.value = node.signature || node.label; loadQuery(); }), button("Execution path", () => { mode.value = "get_execution_path"; mode.onchange(); input.value = node.signature || node.label; target.focus(); }));
      }
    }
    detail.append(actions);
    if (repo && node.kind === "repository") {
      const freshness = el("p", "Checking index freshness…");
      detail.append(freshness);
      ui.api("/api/status", { repo: repo.name }).then(data => {
        const info = data.status || {};
        freshness.textContent = (data.last_indexed_ms ? "Indexed " + ui.timeAgo(Math.max(0, Date.now() - data.last_indexed_ms)) : "Index time unavailable") +
          (info.last_commit ? " · " + info.last_commit.slice(0, 12) : "") +
          (info.phase_b_dirty || (info.last_commit && info.phase_b_commit !== info.last_commit) ? " · Semantic coverage pending or stale" : "");
      }, error => { freshness.textContent = error.message; });
    }
    if (node.kind === "repository") {
      const relationships = state.base?.edges.filter(edge => edge.source === node.id || edge.target === node.id) || [];
      detail.append(el("h3", "System relationships"));
      if (!relationships.length) detail.append(el("p", "No verified repository dependencies in this scope."));
      for (const edge of relationships) {
        const source = state.base.nodes.find(n => n.id === edge.source);
        const destination = state.base.nodes.find(n => n.id === edge.target);
        if (source && destination) {
          const row = el("div", null, "detail-card");
          row.append(button(source.label + " → " + destination.label, () => selectEdge(edge, source, destination)));
          detail.append(row);
        }
      }
    }
    if (node.path) appendLocation(detail, { ...node, symbol: node.label }, "Indexed location");
    if (node.path && node.kind !== "file") detail.append(button("Explore symbol relationships", () => { mode.value = "graph"; mode.onchange(); input.value = node.signature || node.label; loadQuery(); }));
    const element = graph.getElementById(node.id);
    if (element.length) { graph.elements().unselect(); element.select(); }
    renderTree();
  }
  async function selectEdge(edge, source, dest) {
    const seq = ++detailSequence;
    $("selection").textContent = edge.kind;
    detail.replaceChildren(el("h3", source.label + " → " + dest.label), el("p", edge.kind + " · " + (edge.provenance || (edge.aggregate ? "aggregated indexed dependencies" : "indexed relationship"))));
    const actions = el("div", null, "detail-actions");
    for (const n of [source, dest]) {
      const repo = repoFor(n.repo);
      if (repo) actions.append(link(repo.name + " graph", "/graph", { repo: repo.name, mode: "overview" }));
    }
    detail.append(actions);
    if (edge.site) { appendLocation(detail, edge.site.source, "Source"); appendLocation(detail, edge.site.target || edge.site.candidate_definition, edge.site.target ? "Resolved target" : "Candidate definition"); return; }
    if (!edge.evidence) {
      appendLocation(detail, { ...source, path: source.path || "", symbol: source.label }, "Source definition");
      for (const line of edge.call_lines || []) appendLocation(detail, { ...source, line, symbol: source.label }, "Indexed call site");
      appendLocation(detail, { ...dest, path: dest.path || "", symbol: dest.label }, "Destination"); return;
    }
    const evidence = edge.evidence;
    detail.append(el("h3", evidence.package ? evidence.package + (evidence.version ? " " + evidence.version : "") : "Compiler-resolved dependency"));
    if (evidence.manifest) detail.append(el("p", evidence.manifest + " → " + evidence.provider_manifest));
    if (evidence.provider_commit) detail.append(el("p", "Provider commit " + evidence.provider_commit.slice(0, 12)));
    const message = el("p", "Loading indexed connection evidence…"); detail.append(message);
    try {
      const data = await ui.api("/api/system-connection", { source: evidence.source, target: evidence.target });
      if (seq !== detailSequence) return;
      message.textContent = (data.total_sites ?? data.sites.length) + " occurrences" + (data.truncated ? " · Showing " + data.sites.length : "") + (data.partial ? " · Partial or stale coverage" : "");
      for (const site of data.sites) {
        const card = el("div", null, "detail-card");
        card.append(el("strong", site.kind + " · " + (site.evidence === "lsif" ? "Compiler-resolved" : "Source syntax candidate")));
        appendLocation(card, site.source, "Source");
        if (site.source.code) card.append(el("pre", site.source.code));
        if (site.target || site.candidate_definition) appendLocation(card, site.target || site.candidate_definition, site.target ? "Resolved target" : "Candidate definition");
        detail.append(card);
      }
      if (!data.sites.length) detail.append(el("p", "No indexed symbol occurrences for this dependency."));
    } catch (error) { if (seq === detailSequence) message.textContent = error.message; }
  }
  graph.on("tap", "node", event => selectNode(event.target.data()));
  graph.on("dbltap", "node", event => { const n = event.target.data(); if (expandable(n)) expand(n); });
  graph.on("tap", "edge", event => selectEdge(event.target.data(), event.target.source().data(), event.target.target().data()));
  function drawMinimap() {
    const ctx = minimap.getContext("2d"), w = minimap.width, h = minimap.height;
    ctx.clearRect(0, 0, w, h);
    if (!graph.nodes().length) return;
    const bounds = graph.elements().boundingBox(), scale = Math.min((w - 12) / Math.max(1, bounds.w), (h - 12) / Math.max(1, bounds.h));
    const x = v => 6 + (v - bounds.x1) * scale, y = v => 6 + (v - bounds.y1) * scale;
    ctx.fillStyle = "#9aabc0";
    graph.nodes().forEach(n => { const p = n.position(); ctx.fillRect(x(p.x)-2,y(p.y)-2,4,4); });
    const view = graph.extent();
    ctx.strokeStyle = "#df983f"; ctx.strokeRect(x(view.x1), y(view.y1), view.w*scale, view.h*scale);
    minimap.onclick = event => {
      const rect = minimap.getBoundingClientRect(), px = (event.clientX-rect.left)*w/rect.width, py = (event.clientY-rect.top)*h/rect.height;
      graph.pan({ x: graph.width()/2 - ((px-6)/scale + bounds.x1)*graph.zoom(), y: graph.height()/2 - ((py-6)/scale + bounds.y1)*graph.zoom() });
    };
  }
  let minimapFrame = 0;
  graph.on("viewport position", () => {
    if (minimapFrame) return;
    minimapFrame = requestAnimationFrame(() => { minimapFrame = 0; drawMinimap(); });
  });
  let canvasSize = { width: 0, height: 0 };
  new ResizeObserver(([entry]) => {
    const { width, height } = entry.contentRect;
    if (!width || !height) return;
    const changed = width !== canvasSize.width || height !== canvasSize.height;
    canvasSize = { width, height };
    graph.resize();
    if (changed && graph.nodes().length) {
      if (width < 600 && graph.nodes().length > 40 && state.selected && graph.getElementById(state.selected).length) {
        fitSelection(state.selected);
      } else graph.fit(undefined, 35);
    }
    drawMinimap();
  }).observe(canvas);
  $("fit").onclick = () => graph.fit(undefined, 35);
  $("zoom-in").onclick = () => graph.zoom({ level: graph.zoom()*1.25, renderedPosition: { x: graph.width()/2, y: graph.height()/2 } });
  $("zoom-out").onclick = () => graph.zoom({ level: graph.zoom()/1.25, renderedPosition: { x: graph.width()/2, y: graph.height()/2 } });
  $("fullscreen").onclick = async () => { try { if (document.fullscreenElement) await document.exitFullscreen(); else await $("stage").requestFullscreen(); } catch (error) { status.textContent = error.message; } };
  $("repo-filter").oninput = renderTree;
  $("filter").onchange = filterGraph;
  mode.onchange = () => {
    target.hidden = mode.value !== "get_execution_path"; repoSelect.hidden = mode.value !== "get_blast_radius";
    input.placeholder = mode.value === "get_blast_radius" ? "Repository-relative file" : "Find repository or symbol";
  };
  async function loadQuery() {
    const generation = ++state.generation; state.pending.clear(); ++detailSequence;
    const query = input.value.trim(), selectedMode = mode.value;
    state.path = null;
    status.textContent = "Searching…";
    try {
      if (selectedMode !== "graph") {
        const args = selectedMode === "get_context" ? { query, token_budget: 4096 } : selectedMode === "get_execution_path" ? { source: query, sink: target.value.trim() } : selectedMode === "get_blast_radius" ? { file: query, repo: repoSelect.value } : { symbol: query };
        const result = await ui.api("/api/system-tool/" + selectedMode, args);
        if (generation !== state.generation) return;
        const text = ui.stripEnvelope(result.text);
        if (selectedMode === "get_execution_path") {
          const steps = text.split("\n").map(line => /^\[([^\]]+)\]\s+(.+?)\s+@\s+(.+):(\d+)$/.exec(line.trim())).filter(Boolean);
          if (steps.length) {
            const data = await ui.api("/api/system-graph", { query, depth: "4" });
            if (generation !== state.generation) return;
            const ids = steps.map(([, repo, signature, path, line]) => data.nodes?.find(n =>
              n.repo === repo && n.path === path && (n.line === Number(line) || n.label === signature.replace(/^[^:]+:/, ""))
            )?.id).filter(Boolean);
            if (ids.length) {
              state.search = data; state.path = ids; state.focus = null;
              canvas.parentElement.hidden = false; output.hidden = true; graph.resize(); render();
              status.textContent += " · " + ids.length + "/" + steps.length + " execution path symbols visible";
              detail.replaceChildren(el("h3", "Execution path"), el("pre", text));
              $("selection").textContent = "Execution path";
              return;
            }
          }
        }
        canvas.parentElement.hidden = true; output.hidden = false; output.textContent = text; status.textContent = "Query complete"; return;
      }
      canvas.parentElement.hidden = false; output.hidden = true; graph.resize();
      const exact = state.base?.nodes.find(n => n.label.toLowerCase() === query.toLowerCase());
      if (exact) { state.search = null; state.focus = exact.id; render(); if (!state.children.has(exact.id)) await expand(exact); else selectNode(exact); return; }
      const results = query ? await ui.api("/api/system-graph", { query, depth: $("depth").value }) : null;
      if (generation !== state.generation) return;
      if (results && !Array.isArray(results.nodes)) throw new Error("Symbol graph is unavailable");
      state.search = results;
      state.focus = null; render();
      if (query && !state.search?.nodes?.length) status.textContent = "No matching indexed symbols";
    } catch (error) { if (generation === state.generation) status.textContent = error.message; }
  }
  async function reset() {
    const generation = ++state.generation; ++detailSequence;
    state.children.clear(); state.connections.clear(); state.pending.clear(); state.search = null; state.path = null; state.focus = null; state.selected = null;
    input.value = ""; mode.value = "graph"; mode.onchange(); $("filter").value = ""; $("breadcrumb").textContent = "System / Overview"; $("selection").textContent = "No selection";
    detail.replaceChildren(el("h3", "Explore the system"), el("p", "Select a repository, symbol or relationship to inspect its evidence."));
    output.hidden = true; canvas.parentElement.hidden = false; status.textContent = "Loading repositories…";
    try {
      const data = await ui.api("/api/system-graph");
      if (!Array.isArray(data.nodes)) throw new Error("Repository graph is unavailable");
      if (generation !== state.generation) return;
      state.base = data; graph.resize(); render();
    } catch (error) { if (generation === state.generation) { status.textContent = error.message; detail.append(button("Retry", reset)); } }
  }
  $("search").onclick = loadQuery;
  input.onkeydown = event => { if (event.key === "Enter") loadQuery(); };
  $("depth").onchange = () => { if (input.value.trim() && mode.value === "graph") loadQuery(); };
  $("reset").onclick = () => {
    const url = new URL(location.href); url.searchParams.delete("selection"); url.searchParams.delete("repo");
    history.pushState({}, "", url); reset();
  };
  async function restoreSelection() {
    restoringHistory = true;
    try {
      const id = history.state?.explorerSelection || new URLSearchParams(location.search).get("selection");
      if (!id) { await reset(); return; }
      const root = state.base?.nodes.find(node => id === node.id || id.startsWith(node.id + "/"));
      if (!root) return;
      let current = root;
      while (current.id !== id) {
        if (!state.children.has(current.id)) await expand(current);
        const child = state.children.get(current.id)?.nodes.map(n => ({ ...n, id: nodeId(current.id, n.id), repo: current.repo }))
          .find(n => id === n.id || id.startsWith(n.id + "/"));
        if (!child) break;
        current = child;
      }
      selectNode(current);
    } finally { restoringHistory = false; }
  }
  window.addEventListener("popstate", restoreSelection);
  await reset();
  if (new URLSearchParams(location.search).has("selection")) {
    await restoreSelection();
    return;
  }
  const initialRepo = new URLSearchParams(location.search).get("repo");
  const initial = state.base?.nodes.find(node => repoFor(node.repo)?.name === initialRepo);
  if (initial) {
    restoringHistory = true;
    selectNode(initial);
    restoringHistory = false;
  }
})();
