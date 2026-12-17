<script lang="ts">
  interface TopoNode {
    id: string;
    label?: string;
    kind?: string;
    detail?: string;
  }
  interface TopoEdge {
    from: string;
    to: string;
    label?: string;
  }

  let { spec }: { spec: Record<string, unknown> } = $props();

  const kindOrder = ['internet', 'router', 'gateway', 'interface', 'vlan', 'subnet', 'controller', 'ap', 'wlan', 'client', 'other'];

  function rank(kind: string | undefined): number {
    const idx = kindOrder.indexOf((kind || 'other').toLowerCase());
    return idx === -1 ? kindOrder.length - 1 : idx;
  }

  let nodes = $derived(
    Array.isArray(spec.nodes)
      ? (spec.nodes as TopoNode[]).filter((n) => n && typeof n.id === 'string')
      : []
  );
  let edges = $derived(
    Array.isArray(spec.edges)
      ? (spec.edges as TopoEdge[]).filter((e) => e && e.from && e.to)
      : []
  );

  let layout = $derived.by(() => {
    const cols = new Map<number, TopoNode[]>();
    for (const node of nodes) {
      const r = rank(node.kind);
      if (!cols.has(r)) cols.set(r, []);
      cols.get(r)!.push(node);
    }
    const ranks = [...cols.keys()].sort((a, b) => a - b);
    const colWidth = 178;
    const rowHeight = 78;
    const padX = 42;
    const padY = 46;
    const maxRows = Math.max(1, ...ranks.map((r) => cols.get(r)!.length));
    const width = Math.max(360, ranks.length * colWidth + padX * 2);
    const height = Math.max(180, maxRows * rowHeight + padY * 2);
    const positions = new Map<string, { x: number; y: number; node: TopoNode }>();
    ranks.forEach((r, colIdx) => {
      const list = cols.get(r)!;
      const colHeight = list.length * rowHeight;
      const offsetY = (height - colHeight) / 2;
      list.forEach((node, rowIdx) => {
        positions.set(node.id, {
          x: padX + colIdx * colWidth + 74,
          y: offsetY + rowIdx * rowHeight + 26,
          node
        });
      });
    });
    const links = edges
      .map((edge) => {
        const a = positions.get(edge.from);
        const b = positions.get(edge.to);
        if (!a || !b) return null;
        return {
          ...edge,
          x1: a.x,
          y1: a.y,
          x2: b.x,
          y2: b.y,
          mx: (a.x + b.x) / 2,
          my: (a.y + b.y) / 2
        };
      })
      .filter(Boolean) as Array<TopoEdge & { x1: number; y1: number; x2: number; y2: number; mx: number; my: number }>;
    return { width, height, positions: [...positions.values()], links };
  });

  function truncate(text: string, max = 22): string {
    return text.length > max ? text.slice(0, max - 1) + '…' : text;
  }
</script>

{#if nodes.length === 0}
  <div class="banner banner-info">
    No topology nodes in this artifact. The agent or a read tool can create a topology artifact with
    <code>nodes</code> and <code>edges</code>.
  </div>
{:else}
  <div class="artifact-diagram">
    <svg
      viewBox={`0 0 ${layout.width} ${layout.height}`}
      width={layout.width}
      height={layout.height}
      role="img"
      aria-label="Network topology diagram"
    >
      <defs>
        <marker id="rc-arrow" viewBox="0 0 10 10" refX="9" refY="5" markerWidth="6" markerHeight="6" orient="auto-start-reverse">
          <path d="M 0 1 L 8 5 L 0 9 z" class="edge-arrow" />
        </marker>
      </defs>
      {#each layout.links as link, i (i)}
        <path
          d={`M ${link.x1} ${link.y1} C ${link.x1 + 40} ${link.y1}, ${link.x2 - 40} ${link.y2}, ${link.x2} ${link.y2}`}
          class="edge-line"
          marker-end="url(#rc-arrow)"
        />
        {#if link.label}
          <text x={link.mx} y={link.my - 5} text-anchor="middle" class="edge-label">{link.label}</text>
        {/if}
      {/each}
      {#each layout.positions as pos (pos.node.id)}
        <g class={`topo-node topo-${(pos.node.kind || 'other').toLowerCase()}`}>
          <rect x={pos.x - 72} y={pos.y - 22} width="144" height="44" rx="10" />
          <text x={pos.x} y={pos.y - 4} text-anchor="middle" class="node-label">
            {truncate(pos.node.label || pos.node.id)}
          </text>
          {#if pos.node.detail}
            <text x={pos.x} y={pos.y + 12} text-anchor="middle" class="node-detail">
              {truncate(pos.node.detail, 26)}
            </text>
          {/if}
          <title>{(pos.node.kind || 'node') + ': ' + (pos.node.label || pos.node.id) + (pos.node.detail ? ' — ' + pos.node.detail : '')}</title>
        </g>
      {/each}
    </svg>
  </div>
{/if}

<style>
  svg {
    font-family: var(--font-sans);
  }
  .edge-line {
    fill: none;
    stroke: var(--border);
    stroke-width: 1.5;
  }
  .edge-arrow {
    fill: var(--border);
  }
  .edge-label {
    fill: var(--text-faint);
    font-size: 9.5px;
  }
  .topo-node rect {
    fill: var(--bg-elevated);
    stroke: var(--border);
    stroke-width: 1.2;
  }
  .topo-node:hover rect {
    stroke: var(--accent);
  }
  .topo-router rect {
    fill: var(--accent-soft);
    stroke: var(--accent);
  }
  .topo-vlan rect {
    fill: var(--violet-bg);
    stroke: var(--violet);
  }
  .topo-wlan rect,
  .topo-ap rect {
    fill: var(--success-bg);
    stroke: var(--success);
  }
  .topo-internet rect {
    fill: var(--warn-bg);
    stroke: var(--warn);
  }
  .node-label {
    fill: var(--text);
    font-size: 11px;
    font-weight: 650;
  }
  .node-detail {
    fill: var(--text-muted);
    font-size: 9.5px;
  }
</style>
