import { describe, expect, it } from 'vitest';
import type { HopStats, NetworkSummary } from '../types';
import { gradePill, gradeTone, hopLine, msText, tone } from './network';

const summary = (over: Partial<NetworkSummary>) =>
  ({ watching: true, offline: false, median: 18, grade: 'fair', ...over }) as NetworkSummary;

describe('the grade pill', () => {
  it.each([
    ['nothing yet', null, 'Off', ''],
    ['not watching', summary({ watching: false, offline: true }), 'Off', ''],
    ['offline', summary({ offline: true }), 'Offline', 'poor'],
    ['offline before any reply', summary({ offline: true, median: null }), 'Offline', 'poor'],
    ['measuring', summary({ median: null }), '…', ''],
    ['graded', summary({ grade: 'good' }), 'Good', 'good'],
  ] as const)('%s: "%s", toned "%s"', (_, now, text, tone) => {
    expect(gradePill(now)).toBe(text);
    expect(gradeTone(now)).toBe(tone);
  });
});

describe('a reading', () => {
  it.each([
    [null, '—', ''],
    [4.2, '4.2 ms', ''],
    [100, '100 ms', 'warn'],
    [299.6, '300 ms', 'warn'],
    [300, '300 ms', 'bad'],
  ] as const)('%s ms reads "%s", toned "%s"', (value, text, toned) => {
    expect(msText(value)).toBe(text);
    expect(tone(value, 100, 300)).toBe(toned);
  });
});

describe('a hop in the copied summary', () => {
  const stats = (over: Partial<HopStats>) =>
    ({
      median: 4,
      p95: 9.4,
      jitter: 1.2,
      loss: 0,
      sent: 10,
      last: 4,
      lastLost: false,
      ...over,
    }) as HopStats;

  it('reads its numbers in ms', () => {
    expect(hopLine('Router', stats({}))).toBe(
      'Router: median 4 ms, p95 9.4 ms, jitter 1.2 ms, 0% loss'
    );
  });

  it('shows a bare dash where there is no reading', () => {
    expect(hopLine('DNS', stats({ median: null, p95: null, jitter: null, sent: 0 }))).toBe(
      'DNS: median —, p95 —, jitter —, 0% loss'
    );
  });
});
