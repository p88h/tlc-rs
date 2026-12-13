# Chapter 9 — Domain Map and Blast Radius (`09-Domain-Map-And-Blast-Radius-LLM`)
> **Human Edition**: [`09-Domain-Map-And-Blast-Radius`](./09-Domain-Map-And-Blast-Radius)
> **Interactive page**: [`09-Domain-Map-And-Blast-Radius.html`](./09-Domain-Map-And-Blast-Radius.html)
## 1. `5W2H` Context Header
```text
WHO=llm-agent
WHAT=DOMAIN_MAP_BLAST_RADIUS_PAGE
WHEN=inspecting-v0.3.0-component-impact
WHERE=wiki/09-Domain-Map-And-Blast-Radius.html,xtask/generators/domainmap_blast_radius.py
WHY=inspect-component-impact-without-a-live-server
HOW=aggregate-entities-by-crate-and-use-cargo-path-dependencies
HOW_MUCH=entities=7722,relations=6278,components=14,cargo_edges=34,root_entities=24
```
## 2. Data Contract
| Item | Value |
| :--- | :--- |
| Release | `v0.3.0` at `d55b146` (`rc/v0.3.0`) |
| ASB entities | `7,722` |
| ASB relations | `6,278` |
| Components | `14` |
| Displayed entities | `7,693` |
| Root entities outside components | `24` |
| Cargo dependency edges | `34` |
| Runtime server | Not required |
## 3. Controls
| Control | Function |
| :--- | :--- |
| Node click | Show dependencies, dependents, and commit history |
| Blast toggle | Enable impact selection |
| Depth | Select one, two, or three hops |
| Direction | Select outgoing, incoming, or both |
| Summary | Count components, entities, and relations |
Outgoing edges show dependencies. Incoming edges show dependents. `both` combines both sets.
## 4. Regeneration
```sh
python3 xtask/generators/domainmap_blast_radius.py \
  <exported-domainmap-graph.html> \
  wiki/09-Domain-Map-And-Blast-Radius.html \
  <v0.3.0-worktree> \
  v0.3.0
```
The input comes from `domainmap_view-export`. The script aggregates entities by component and reads Cargo path dependencies.
## 5. Limits
1. Treat the page as a static snapshot.
2. Do not expect live RAG search or live ASB queries.
3. Do not treat Cargo edges as runtime calls.
4. Do not assign the `24` root entities to a component node.
5. Do not add private model data to the page.