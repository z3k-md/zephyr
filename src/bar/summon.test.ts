import { describe, expect, it } from 'vitest';
import { whereToOpen, type Opening, type SummonState } from './summon';

const SECOND = 1000;
const MINUTE = 60 * SECOND;

/** Hidden ten seconds ago on the empty main bar, with returning to modes on. */
function at(over: Partial<SummonState> = {}): SummonState {
  return {
    hiddenMs: 10 * SECOND,
    settings: { returnToMode: true, resumeSeconds: 120 },
    view: 'root',
    parked: '',
    scoped: false,
    query: '',
    ...over,
  };
}

const fresh: Opening = { open: 'fresh', forget: false };
const kept: Opening = { open: 'root', keep: true, refresh: false };
const cleared: Opening = { open: 'root', keep: false, refresh: true };

describe('whereToOpen', () => {
  it.each<[string, Partial<SummonState>, Opening]>([
    // The main bar.
    ['the first summon starts clean', { hiddenMs: null }, cleared],
    ['the first summon clears text typed before it', { hiddenMs: null, query: 'chr' }, cleared],
    ['a quick return keeps the text', { query: 'chr' }, kept],
    ['a quick return to an empty bar asks for its rows again', {}, { ...kept, refresh: true }],
    ['past the resume time the text goes', { hiddenMs: 3 * MINUTE, query: 'chr' }, cleared],
    ['right at the resume time the text goes', { hiddenMs: 120 * SECOND, query: 'chr' }, cleared],
    [
      'the resume time follows Settings',
      { hiddenMs: 3 * MINUTE, query: 'chr', settings: { returnToMode: true, resumeSeconds: 240 } },
      kept,
    ],
    [
      'a resume time of zero never keeps the text',
      { hiddenMs: 1, query: 'chr', settings: { returnToMode: true, resumeSeconds: 0 } },
      cleared,
    ],
    [
      'before settings load, the text is kept for two minutes',
      { hiddenMs: 119 * SECOND, query: 'chr', settings: null },
      kept,
    ],
    [
      'before settings load, the text goes after two minutes',
      { hiddenMs: 121 * SECOND, query: 'chr', settings: null },
      cleared,
    ],

    // Pickers stick past the resume time.
    ['a scoped search sticks', { hiddenMs: 3 * MINUTE, scoped: true, query: 'report' }, kept],
    [
      'an empty scope sticks and asks for its rows again',
      { hiddenMs: 3 * MINUTE, scoped: true },
      { ...kept, refresh: true },
    ],
    ['a notes search sticks', { hiddenMs: 3 * MINUTE, query: '!notes plan' }, kept],
    ['!note sticks too', { hiddenMs: 3 * MINUTE, query: '!NOTE' }, kept],
    [
      'a word that only starts like it does not',
      { hiddenMs: 3 * MINUTE, query: '!notebook' },
      cleared,
    ],

    // Views and the parked workspace.
    ['a view reopens where it was', { view: 'clip', query: 'chr' }, { open: 'view' }],
    ['a workspace reopens where it was', { view: 'shell', parked: 'shell' }, { open: 'view' }],
    [
      'a view reopens past the resume time',
      { view: 'resources', hiddenMs: 4 * MINUTE },
      { open: 'view' },
    ],
    [
      'the main bar goes back into the parked workspace',
      { parked: 'shell' },
      { open: 'workspace', id: 'shell' },
    ],
    [
      'the parked workspace wins over text on the main bar',
      { parked: 'typing', query: 'chr', scoped: true },
      { open: 'workspace', id: 'typing' },
    ],
    ['a parked view that is no workspace is ignored', { parked: 'clip', query: 'chr' }, kept],

    // Hidden over five minutes.
    ['over five minutes starts fresh', { hiddenMs: 5 * MINUTE + 1, query: 'chr' }, fresh],
    ['five minutes exactly does not', { hiddenMs: 5 * MINUTE, view: 'clip' }, { open: 'view' }],
    ['over five minutes leaves a view', { hiddenMs: 6 * MINUTE, view: 'clip' }, fresh],
    ['over five minutes drops a scope', { hiddenMs: 6 * MINUTE, scoped: true }, fresh],
    [
      'over five minutes forgets the parked workspace',
      { hiddenMs: 6 * MINUTE, view: 'shell', parked: 'shell' },
      { open: 'fresh', forget: true },
    ],
    [
      'over five minutes starts fresh before settings load',
      { hiddenMs: 6 * MINUTE, settings: null, parked: 'shell' },
      { open: 'fresh', forget: true },
    ],

    // Returning to modes turned off.
    [
      'with returning off, every summon starts fresh',
      { settings: { returnToMode: false, resumeSeconds: 120 }, query: 'chr' },
      fresh,
    ],
    [
      'with returning off, the first summon does too',
      { settings: { returnToMode: false, resumeSeconds: 120 }, hiddenMs: null },
      fresh,
    ],
    [
      'with returning off, a view is left',
      { settings: { returnToMode: false, resumeSeconds: 120 }, view: 'clip', scoped: true },
      fresh,
    ],
    // The app keeps remembering the workspace here; only the five-minute rule clears it.
    [
      'with returning off, a parked workspace is dropped but not forgotten',
      { settings: { returnToMode: false, resumeSeconds: 120 }, view: 'shell', parked: 'shell' },
      fresh,
    ],
    [
      'with returning off and over five minutes, it is forgotten',
      {
        settings: { returnToMode: false, resumeSeconds: 120 },
        hiddenMs: 6 * MINUTE,
        parked: 'shell',
      },
      { open: 'fresh', forget: true },
    ],
  ])('%s', (_, over, opening) => {
    expect(whereToOpen(at(over))).toEqual(opening);
  });
});
