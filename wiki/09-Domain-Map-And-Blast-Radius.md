# Chapter 9 — Domain Map and Blast Radius (`v0.3.0`)

> **LLM Edition**: Read [`09-Domain-Map-And-Blast-Radius-LLM`](./09-Domain-Map-And-Blast-Radius-LLM) for the compact data contract.

> **Interactive page**: Open [`09-Domain-Map-And-Blast-Radius.html`](./09-Domain-Map-And-Blast-Radius.html).

The page shows the `v0.3.0` workspace as a component graph. It supports local blast-radius exploration without an ASB server.

## 1. Scope and Data

The page uses `rc/v0.3.0` at commit `d55b146`. The ASB domain map contains `7,722` entities and `6,278` relations.

| Item | Value |
| :--- | :--- |
| Components | `14` |
| Displayed entities | `7,693` |
| Root entities outside components | `24` |
| Cargo dependency edges | `34` |
| Release | `v0.3.0` |
| Snapshot source | ASB domain-map analysis of the `rc/v0.3.0` worktree |
| Excluded from the page | `5` entities of an untracked local folder |

The graph aggregates entities by workspace component. Cargo path dependencies provide the edges. The graph does not represent runtime calls.

## 2. Use the Interactive Map

1. Open the interactive HTML page.
2. Select a component to inspect its dependencies and dependents.
3. Enable `blast radius` to activate impact mode.
4. Select a depth of one, two, or three hops.
5. Select outgoing, incoming, or both directions.
6. Select a component to highlight its impact set.
7. Read the package, entity, and relation counts in the toolbar.

Outgoing edges show dependencies. Incoming edges show dependents. The `both` option combines both sets.

## 3. Regenerate the Page

1. Analyze the release worktree with `domainmap_analyze`.
2. Export the graph with `domainmap_view-export`.
3. Run the post-processor with the release worktree and version.

```sh
python3 xtask/generators/domainmap_blast_radius.py \
  <exported-domainmap-graph.html> \
  wiki/09-Domain-Map-And-Blast-Radius.html \
  <v0.3.0-worktree> \
  v0.3.0
```

The script aggregates entities by component. It reads Cargo path dependencies and writes a self-contained page.

## 4. Limits

- The page is a static snapshot.
- The page does not query a live ASB server.
- Cargo dependencies do not represent every runtime relation.
- The `24` root entities do not belong to a component node.
- The page contains no private model data.