// Numbers in a grid, each cell as strong as its value: load by hour, tests by module, use by day.

/** The lowest and highest value there is, or the ones the card names. */
export function range(data) {
  const all = data.rows.flatMap((row) => row.values).filter((value) => value !== null);
  const low = data.low ?? Math.min(...all), high = data.high ?? Math.max(...all);
  return { low, high, part: (value) => (high > low ? Math.min(1, Math.max(0, (value - low) / (high - low))) : 1) };
}

export const heatmap = {
  type: "heatmap",
  guidance: `"heatmap": a grid of numbers shown by strength: {"columns":["Mon","Tue"],"rows":[{"label":"09:00","values":[3,null]}],"unit":"requests","low":0,"high":10,"caption":""}. One value or null for each column; at most 31 columns and 40 rows. unit, low, high and caption are optional. Use it for a pattern over two dimensions, not for a few numbers.`,
  example: { columns: ["Mon", "Tue", "Wed"], rows: [{ label: "Morning", values: [3, 8, null] }, { label: "Evening", values: [1, 2, 5] }], unit: "runs", caption: "Runs by time of day" },
  refused: { columns: ["Mon", "Tue"], rows: [{ label: "Morning", values: [3] }] },
  make: ({ isObject, line, number, bad, names }) => ({
    label: "Heat map",
    actions: {},
    check(data) {
      const columns = names(data.columns, 31);
      if (!columns.length || !Array.isArray(data.columns) || data.columns.length !== columns.length) return bad("A heat map needs 1 to 31 named columns.");
      if (!Array.isArray(data.rows) || !data.rows.length || data.rows.length > 40) return bad("A heat map needs 1 to 40 rows.");
      const rows = [];
      for (const raw of data.rows) {
        const label = isObject(raw) ? line(raw.label, 60) : "";
        if (!label || !Array.isArray(raw.values) || raw.values.length !== columns.length) return bad("Each row needs a label and one value for each column.");
        const values = raw.values.map((value) => (value === null ? null : number(value)));
        if (values.some((value, at) => value === null && raw.values[at] !== null)) return bad("A value is a number, or null where there is none.");
        rows.push({ label, values });
      }
      if (!rows.some((row) => row.values.some((value) => value !== null))) return bad("A heat map needs at least one value.");
      const [low, high] = [data.low, data.high].map((value) => (value === undefined ? null : number(value)));
      if (low !== null && high !== null && low >= high) return bad("`low` has to be below `high`.");
      return { ok: true, data: { columns, rows, unit: line(data.unit, 24), low, high, caption: line(data.caption, 200) } };
    },
    text: (data) => [data.caption, ...data.rows.map((row) => `${row.label}: ${row.values.map((value, at) => `${data.columns[at]} ${value ?? "nothing"}`).join(", ")}${data.unit ? ` ${data.unit}` : ""}`)].filter(Boolean),
  }),
};
