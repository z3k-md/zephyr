import { describe, expect, it } from 'vitest';
import type { NetworkBucket, ResourceRow } from '../types';
import { AppTrends, sparkline } from './resourceHistory';
import { latencyCeiling, networkWindow } from './network';

describe('resource history', () => {
  it('uses the available time span without joining separate runs', () => {
    const { line, area } = sparkline([
      { age: 30, value: 3 },
      { age: 24, value: 2 },
      { age: 5, value: 1 },
      { age: 0, value: 4 },
    ]);
    expect(line).toMatch(/^M0\.0,/);
    expect(line).toContain('L120.0,');
    expect(line.match(/M/g)).toHaveLength(2);
    expect(area.match(/Z/g)).toHaveLength(2);
  });

  it('handles startup and an idle system', () => {
    expect(sparkline([])).toEqual({ line: '', area: '' });
    expect(sparkline([{ age: 0, value: 0 }]).line).toBe('M120.0,27.0');
  });

  it('tracks both metrics by app across sorting and expires old readings', () => {
    const trends = new AppTrends();
    const app = { key: 'a', windowed: true, cpu: 1, memory: 10 } as ResourceRow;
    const second = { ...app, key: 'b', cpu: 4 };
    trends.record([app, second, { ...app, key: 'hidden', windowed: false }], 1);
    trends.record([second, { ...app, cpu: 2, memory: 20 }], 2);
    trends.record([app], 2.1);
    expect(trends.readings('a', 'cpu', 2)).toEqual([
      { age: 1, value: 1 },
      { age: 0, value: 2 },
    ]);
    expect(trends.readings('hidden', 'cpu', 2)).toEqual([]);
    trends.record([], 62);
    expect(trends.readings('a', 'memory', 62)).toEqual([{ age: 60, value: 20 }]);
    trends.record([], 63);
    expect(trends.readings('b', 'cpu', 63)).toEqual([]);
  });
});

describe('network history', () => {
  const empty: NetworkBucket = {
    median: null,
    p95: null,
    sent: 0,
    lost: 0,
    down: 0,
    up: 0,
    flags: 0,
  };
  it('trims only empty leading buckets, preserving loss, events, traffic and gaps', () => {
    expect(networkWindow([empty, empty])).toEqual([]);
    for (const reading of [
      { sent: 1, lost: 1 },
      { flags: 16 },
      { down: 16 },
      { up: 12 },
      { median: 0 },
    ]) {
      const first = { ...empty, ...reading };
      expect(networkWindow([empty, first, empty])).toEqual([first, empty]);
    }
  });
  it('includes P95 in the scale and caps outliers', () => {
    expect(latencyCeiling([])).toBe(50);
    expect(latencyCeiling([{ ...empty, median: 44, p95: 165 }])).toBe(200);
    expect(latencyCeiling([{ ...empty, median: 1500 }])).toBe(1000);
  });
});
