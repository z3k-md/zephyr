import type { ResourceRow } from '../types';

export interface Reading {
  age: number;
  value: number;
}

/** Oldest first. Scale to the collected interval, leaving sleep gaps and stale tails blank. */
export function sparkline(points: Reading[], ceiling?: number) {
  const top = ceiling ?? Math.max(1, ...points.map((p) => p.value)) * 1.1;
  const span = Math.max(1, points[0]?.age ?? 0);
  let line = '';
  let area = '';
  let start = '';
  let end = '';
  let previous: number | undefined;
  for (const { age, value } of points) {
    const x = (120 * (1 - age / span)).toFixed(1);
    const y = (27 - Math.min(1, value / top) * 25).toFixed(1);
    // The backend combines up to 7.5 seconds per point.
    if (previous === undefined || previous - age > 12) {
      if (start) area += `L${end},28H${start}Z`;
      start = x;
      line += `M${x},${y}`;
      area += `M${x},${y}`;
    } else {
      line += `L${x},${y}`;
      area += `L${x},${y}`;
    }
    end = x;
    previous = age;
  }
  if (start) area += `L${end},28H${start}Z`;
  return { line, area };
}

/** Keep one minute of app readings from the existing ticks. No per-row IPC or background polling. */
export class AppTrends {
  private samples = new Map<string, { at: number; cpu: number; memory: number }[]>();

  record(rows: ResourceRow[], now: number) {
    const cutoff = now - 60;
    for (const [key, history] of this.samples) {
      while (history.length && history[0].at < cutoff) history.shift();
      if (!history.length) this.samples.delete(key);
    }
    for (const { key, windowed, cpu, memory } of rows) {
      if (!windowed || cpu === null || memory === null) continue;
      const history = this.samples.get(key) ?? [];
      if (history.length && now - history[history.length - 1].at < 0.5) continue;
      history.push({ at: now, cpu, memory });
      this.samples.set(key, history);
    }
  }

  readings(key: string, metric: 'cpu' | 'memory', now: number): Reading[] {
    return (this.samples.get(key) ?? []).map((point) => ({
      age: now - point.at,
      value: point[metric],
    }));
  }
}
