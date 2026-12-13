import json
import sys
import tomllib
from pathlib import Path


def replace_once(text, old, new, label):
    count = text.count(old)
    if count != 1:
        raise SystemExit(f"{label}: expected one marker, found {count}")
    return text.replace(old, new, 1)


def cargo_components(workspace):
    components = {}
    for manifest in workspace.glob("*/Cargo.toml"):
        if not manifest.is_file():
            continue
        data = tomllib.loads(manifest.read_text())
        name = data.get("package", {}).get("name")
        if name:
            components[manifest.parent.name] = name
    return components


def cargo_edges(workspace, components):
    edges = []
    for directory, source in sorted(components.items()):
        manifest = workspace / directory / "Cargo.toml"
        data = tomllib.loads(manifest.read_text())
        for section in ("dependencies", "build-dependencies", "dev-dependencies"):
            for name, spec in data.get(section, {}).items():
                if not isinstance(spec, dict) or "path" not in spec:
                    continue
                target_dir = (manifest.parent / spec["path"]).resolve().name
                target = components.get(target_dir)
                if target and target != source:
                    edges.append({"source": source, "target": target, "kind": "depends", "weight": 1})
    return edges


def aggregate_graph(text, workspace):
    marker = "const DATA = "
    start = text.index(marker) + len(marker)
    end = text.index(";\n", start)
    data = json.loads(text[start:end])
    components = cargo_components(workspace)
    counts = {}
    for node in data["nodes"]:
        rel = node["pkg"].replace("tlc-rs/", "", 1)
        component = rel.split("/")[0] or "tlc-rs"
        counts[component] = counts.get(component, 0) + node["count"]
    nodes = [
        {
            "id": name,
            "pkg": name,
            "label": name,
            "count": count,
            "group": name,
        }
        for name, count in sorted(counts.items())
    ]
    edges = [edge for edge in cargo_edges(workspace, components) if edge["source"] in counts and edge["target"] in counts]
    payload = json.dumps({"nodes": nodes, "edges": edges}, separators=(",", ":")).replace("<", "\\u003c")
    return text[:start] + payload + text[end:]


def main():
    if len(sys.argv) != 5:
        raise SystemExit(
            "usage: domainmap_blast_radius.py <input.html> <output.html> <workspace-root> <release>"
        )
    source = Path(sys.argv[1])
    target = Path(sys.argv[2])
    workspace = Path(sys.argv[3]).resolve()
    release = sys.argv[4]
    text = source.read_text()
    text = text.replace(str(workspace), "tlc-rs")
    text = text.replace(
        "<title>Domain Map — tlc-rs</title>",
        f"<title>Domain Map — tlc-rs {release}</title>",
    )
    text = text.replace(
        '<span class="path" id="page-subtitle">pacotes agregados por diretório · relações estruturais do domain map</span>',
        f'<span class="path" id="page-subtitle">release {release} · componentes agregados por crate · dependências Cargo</span>',
    )
    text = text.replace(
        '<span id="stat-nodes-label">pacotes</span>',
        '<span id="stat-nodes-label">componentes</span>',
    )
    text = replace_once(
        text,
        "  @media (prefers-reduced-motion: reduce){",
        """  .chip.on{ background: var(--accent-soft); color: var(--fg); border-color: var(--accent); }
  #blast-controls select{
    font-family: var(--sans); font-size: .74rem; padding: .28rem .4rem;
    border: 1px solid var(--panel-border); border-radius: 5px; background: var(--bg); color: var(--fg-dim);
  }
  #blast-summary{ font-family: var(--mono); font-size: .72rem; color: var(--fg-dim); }
  @media (prefers-reduced-motion: reduce){""",
        "style",
    )
    text = replace_once(
        text,
        '<div class="toolbar">\n',
        '''<div class="toolbar">
  <div class="legend-group" id="blast-controls">
    <span class="legend-label">blast radius</span>
    <button class="chip" id="blast-toggle" aria-pressed="false">off</button>
    <select id="blast-depth" aria-label="Profundidade">
      <option value="1">1 salto</option>
      <option value="2" selected>2 saltos</option>
      <option value="3">3 saltos</option>
    </select>
    <select id="blast-direction" aria-label="Direção">
      <option value="both">ambas</option>
      <option value="out">saída</option>
      <option value="in">entrada</option>
    </select>
    <span id="blast-summary"></span>
  </div>
''',
        "toolbar",
    )
    text = aggregate_graph(text, workspace)
    text = replace_once(
        text,
        '''  const highlightSet = new Set();
  if (activeNode){''',
        '''  let highlightSet = new Set();
  if (blastRoot){
    highlightSet = blastSet;
  } else if (activeNode){''',
        "highlight",
    )
    text = replace_once(
        text,
        "  const highlightActive = !!(activeNode || activeCluster);",
        "  const highlightActive = !!(blastRoot || activeNode || activeCluster);",
        "highlight-active",
    )
    text = replace_once(
        text,
        '''  const n = nodeAt(px, py);
  if (n){ openPanel(n); pinnedNode = n; pinnedCluster = null; return; }
  const g = clusterAt(px, py);
  if (g){ openClusterPanel(g); pinnedCluster = g; pinnedNode = null; return; }
  pinnedNode = null; pinnedCluster = null;
  panel.classList.remove("open");
});''',
        '''  const n = nodeAt(px, py);
  if (n){
    if (blastMode){ blastRoot = n; computeBlast(); }
    openPanel(n); pinnedNode = n; pinnedCluster = null; return;
  }
  const g = clusterAt(px, py);
  if (g){ openClusterPanel(g); pinnedCluster = g; pinnedNode = null; return; }
  if (blastRoot){ clearBlast(); }
  pinnedNode = null; pinnedCluster = null;
  panel.classList.remove("open");
});''',
        "click",
    )
    blast_script = '''
let blastMode = false;
let blastRoot = null;
let blastSet = new Set();
const blastToggle = document.getElementById("blast-toggle");
const blastDepth = document.getElementById("blast-depth");
const blastDirection = document.getElementById("blast-direction");
const blastSummary = document.getElementById("blast-summary");

function clearBlast(){
  blastRoot = null;
  blastSet = new Set();
  blastMode = false;
  blastToggle.textContent = "off";
  blastToggle.classList.remove("on");
  blastToggle.setAttribute("aria-pressed", "false");
  blastSummary.textContent = "";
}

function computeBlast(){
  if (!blastRoot){ clearBlast(); return; }
  const depth = Number(blastDepth.value);
  const direction = blastDirection.value;
  const seen = new Set([blastRoot.id]);
  let frontier = [blastRoot.id];
  for (let level = 0; level < depth; level++){
    const next = [];
    for (const id of frontier){
      if (direction !== "in"){
        for (const edge of outAdj.get(id) || []){
          if (!seen.has(edge.target)){ seen.add(edge.target); next.push(edge.target); }
        }
      }
      if (direction !== "out"){
        for (const edge of inAdj.get(id) || []){
          if (!seen.has(edge.source)){ seen.add(edge.source); next.push(edge.source); }
        }
      }
    }
    frontier = next;
  }
  blastSet = seen;
  const members = nodes.filter(n => seen.has(n.id));
  const entities = members.reduce((total, n) => total + n.count, 0);
  const relationCount = edges.filter(e => seen.has(e.source) && seen.has(e.target)).length;
  blastSummary.textContent = `${members.length} componentes · ${entities.toLocaleString("pt-BR")} entidades · ${relationCount} relações`;
}

blastToggle.addEventListener("click", () => {
  blastMode = !blastMode;
  if (!blastMode){ clearBlast(); return; }
  blastToggle.textContent = "on";
  blastToggle.classList.add("on");
  blastToggle.setAttribute("aria-pressed", "true");
});
blastDepth.addEventListener("change", computeBlast);
blastDirection.addEventListener("change", computeBlast);
'''
    text = replace_once(text, "function loop(){", blast_script + "\nfunction loop(){", "blast-script")
    target.write_text(text)


if __name__ == "__main__":
    main()