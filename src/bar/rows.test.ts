import { describe, expect, it } from 'vitest';
import type { Binding, Snapshot, SuggestionRow, SuggestResponse } from '../types';
import {
  bindingForAlias,
  bindingTarget,
  buildRows,
  groups,
  splitTarget,
  type RowCtx,
} from './rows';

function snapshot(extra: Partial<Snapshot> = {}): Snapshot {
  return {
    clipboard: { enabled: true, shortcut: '' },
    notesShortcut: '',
    viewOpens: [],
    launchGroups: [],
    bindings: [],
    ...extra,
  } as unknown as Snapshot;
}

function ctx(typed: string, extra: Partial<RowCtx> = {}): RowCtx {
  return { snapshot: snapshot(), parkedName: '', typed, ...extra };
}

function row(kind: SuggestionRow['kind'], label: string, extra: Partial<SuggestionRow> = {}) {
  return { kind, label, query: label, target: '', hint: '', ...extra } as SuggestionRow;
}

function response(extra: Partial<SuggestResponse> = {}): SuggestResponse {
  return {
    mode: 'search',
    items: [],
    notice: null,
    preselect: null,
    target: null,
    text: '',
    ...extra,
  };
}

const labels = (rows: SuggestionRow[]) => rows.map((item) => item.label);

describe('groups', () => {
  it('starts a header wherever the section changes', () => {
    const rows = [
      row('app', 'A', { section: 'apps' }),
      row('app', 'B', { section: 'apps' }),
      row('file', 'C', { section: 'files' }),
    ];
    const found = groups(rows).map((group) => [group.title, group.start, group.rows.length]);
    expect(found).toEqual([
      ['Apps', 0, 2],
      ['Files', 2, 1],
    ]);
  });

  it('keeps Google suggestions under the search row', () => {
    const rows = [
      row('query', 'cat', { section: 'web', target: 'web' }),
      row('remote', 'cats', { section: 'web', target: 'web' }),
    ];
    expect(groups(rows)).toHaveLength(1);
    expect(groups(rows)[0].title).toBe('Google');
  });

  it('gives cards no title', () => {
    expect(groups([row('netCard', 'Network', { section: 'card' })])[0].title).toBe('');
  });
});

describe('bindingForAlias', () => {
  const binding: Binding = {
    target: 'view:shell',
    label: 'Shell',
    hotkey: '',
    alias: 'sh',
    direct: false,
  };
  const withBinding = snapshot({ bindings: [binding] });

  it.each([
    ['sh', true],
    [' SH ', true],
    ['shell', false],
    ['', false],
  ])('%j finds it: %s', (alias, found) => {
    expect(bindingForAlias(withBinding, alias)).toBe(found ? binding : undefined);
  });

  it('finds nothing without settings', () => {
    expect(bindingForAlias(null, 'sh')).toBeUndefined();
  });
});

describe('splitTarget', () => {
  it.each([
    ['app:code', 'app', 'code'],
    ['bookmark:https://example.com:8080/a', 'bookmark', 'https://example.com:8080/a'],
    ['view:shell', 'view', 'shell'],
    ['mystery:x:y', 'mystery', 'x:y'],
    ['bare', 'bare', ''],
  ])('reads %s', (target, kind, value) => {
    expect(splitTarget(target)).toEqual({ kind, value });
  });
});

describe('bindingTarget', () => {
  it.each([
    [row('app', 'Code', { appId: 'code' }), 'app:code'],
    [row('bookmark', 'News', { query: 'https://news.example' }), 'bookmark:https://news.example'],
    [row('setting', 'Wi-Fi', { settingId: 'wifi' }), 'setting:wifi'],
    [row('view', 'Shell', { target: 'shell' }), 'view:shell'],
    [row('view', 'Search files', { target: 'scope:files' }), 'scope:files'],
    [row('view', 'Work', { target: 'group:work' }), 'group:work'],
    [row('view', 'Back', { target: 'back' }), null],
    [row('view', 'IP address', { target: 'ip' }), null],
    [row('file', 'notes.txt', { path: '/notes.txt' }), null],
  ])('%#: %s', (item, target) => {
    expect(bindingTarget(item)?.target ?? null).toBe(target);
  });
});

describe('past answers', () => {
  const past = [
    { question: '12 * 7', answer: '84' },
    { question: '5 km to miles', answer: '3.107 mi' },
    { question: '2 ^ 10', answer: '1024' },
    { question: '100 / 4', answer: '25' },
  ];
  const answer = (subtitle: string, icon = 'glyph:calculator') =>
    row('answer', '42', { subtitle, icon, section: 'answer' });

  it('lists the last three under a calculation, leaving out the one typed again', () => {
    const { rows } = buildRows(response({ items: [answer('12 * 7')], preselect: 0 }), {
      ...ctx('12 * 7'),
      pastAnswers: past,
    });
    expect(labels(rows).slice(0, 4)).toEqual(['42', '3.107 mi', '1024', '25']);
    expect(rows[1]).toMatchObject({ kind: 'answer', subtitle: '5 km to miles', target: 'past' });
  });

  it('stays away from time answers and the plain bar', () => {
    const time = buildRows(response({ items: [answer('time in tokyo', 'glyph:clock')] }), {
      ...ctx('time in tokyo'),
      pastAnswers: past,
    });
    expect(labels(time.rows)).toEqual(['42']);
    const search = buildRows(response({ items: [row('app', 'Excel')] }), {
      ...ctx('exc'),
      pastAnswers: past,
    });
    expect(labels(search.rows)).not.toContain('84');
  });
});
