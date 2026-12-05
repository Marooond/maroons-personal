// Squarified treemap layout (Bruls, Huizing, van Wijk). Pure; unit-tested.

export interface TItem {
  key: string;
  value: number;
}

export interface TRect extends TItem {
  x: number;
  y: number;
  w: number;
  h: number;
}

function worst(row: number[], side: number): number {
  const s = row.reduce((a, b) => a + b, 0);
  if (s === 0) return Infinity;
  const max = Math.max(...row);
  const min = Math.min(...row);
  return Math.max((side * side * max) / (s * s), (s * s) / (side * side * min));
}

export function squarify(items: TItem[], x: number, y: number, w: number, h: number): TRect[] {
  const data = items.filter((i) => i.value > 0).sort((a, b) => b.value - a.value);
  const total = data.reduce((a, b) => a + b.value, 0);
  if (!data.length || total === 0 || w <= 0 || h <= 0) return [];
  const scale = (w * h) / total;
  const areas = data.map((d) => d.value * scale);
  const out: TRect[] = [];
  let i = 0;
  let rx = x,
    ry = y,
    rw = w,
    rh = h;
  while (i < data.length) {
    const side = Math.min(rw, rh);
    const row: number[] = [areas[i]!];
    let j = i + 1;
    while (j < data.length && worst([...row, areas[j]!], side) <= worst(row, side)) {
      row.push(areas[j]!);
      j++;
    }
    const sum = row.reduce((a, b) => a + b, 0);
    if (rw >= rh) {
      const colW = sum / rh;
      let cy = ry;
      row.forEach((a, k) => {
        const hh = a / colW;
        out.push({ ...data[i + k]!, x: rx, y: cy, w: colW, h: hh });
        cy += hh;
      });
      rx += colW;
      rw -= colW;
    } else {
      const rowH = sum / rw;
      let cx = rx;
      row.forEach((a, k) => {
        const ww = a / rowH;
        out.push({ ...data[i + k]!, x: cx, y: ry, w: ww, h: rowH });
        cx += ww;
      });
      ry += rowH;
      rh -= rowH;
    }
    i = j;
  }
  return out;
}
