<script lang="ts">
  let { spec }: { spec: Record<string, unknown> } = $props();

  type Column = string | { key?: string; label?: string };

  let columns = $derived(
    Array.isArray(spec.columns) ? (spec.columns as Column[]).filter((c) => c !== null && c !== undefined) : []
  );
  let rows = $derived(
    Array.isArray(spec.rows) ? (spec.rows as unknown[]).filter((r) => r !== null && r !== undefined) : []
  );

  let headers = $derived(
    columns.map((c, i) =>
      typeof c === 'string' ? c : c.label || c.key || `Column ${i + 1}`
    )
  );

  function cellValue(row: unknown, col: Column): string {
    let value: unknown;
    if (Array.isArray(row)) {
      const idx = columns.indexOf(col);
      value = row[idx];
    } else if (row && typeof row === 'object') {
      const key = typeof col === 'string' ? col : col.key;
      if (key) value = (row as Record<string, unknown>)[key];
    }
    if (value === null || value === undefined || value === '') return '—';
    if (typeof value === 'boolean') return value ? 'yes' : 'no';
    if (typeof value === 'object') {
      try {
        return JSON.stringify(value);
      } catch {
        return String(value);
      }
    }
    return String(value);
  }
</script>

{#if columns.length === 0}
  <div class="banner banner-warn">This table widget has no columns.</div>
  <pre class="code">{JSON.stringify(spec, null, 2)}</pre>
{:else}
  <div class="table-wrap artifact-table">
    <table class="data">
      <thead>
        <tr>
          {#each headers as header, i (i)}
            <th>{header}</th>
          {/each}
        </tr>
      </thead>
      <tbody>
        {#each rows as row, r (r)}
          <tr>
            {#each columns as col, c (c)}
              <td>{cellValue(row, col)}</td>
            {/each}
          </tr>
        {/each}
        {#if rows.length === 0}
          <tr>
            <td colspan={columns.length} class="faint">No rows returned.</td>
          </tr>
        {/if}
      </tbody>
    </table>
    {#if spec.caption}
      <div class="faint small table-caption">{String(spec.caption)}</div>
    {/if}
  </div>
{/if}
