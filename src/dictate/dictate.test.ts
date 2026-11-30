import { describe, expect, it } from 'vitest';
import { dictateHint, listeningCopy, outcomeMessage, smoothLevel, transcriptText } from './dictate';

describe('transcriptText', () => {
  it('keeps the whole transcript, line breaks included', () => {
    expect(transcriptText('hello')).toBe('hello');
    expect(transcriptText('one\ntwo\nthree')).toBe('one\ntwo\nthree');
    expect(transcriptText('hello\n')).toBe('hello\n');
  });

  it('turns Windows and old Mac line endings into one break', () => {
    expect(transcriptText('a\r\nb\rc')).toBe('a\nb\nc');
  });

  it('shows nothing for blank input', () => {
    expect(transcriptText('')).toBe('');
    expect(transcriptText('   \n  ')).toBe('');
  });
});

describe('dictateHint', () => {
  it('tells a held shortcut to release', () => {
    expect(dictateHint('listening', false, false)).toBe('Release to insert');
    expect(dictateHint('listening', false, true)).toBe('Release to insert');
  });

  it('tells a latched session how to finish, with the keys only Windows has', () => {
    expect(dictateHint('listening', true, false)).toBe('Enter to insert · Esc to cancel');
    expect(dictateHint('listening', true, true)).toBe('Press the shortcut again to insert');
  });

  it('says inserting while the words go out', () => {
    expect(dictateHint('finishing', false, false)).toBe('Inserting…');
    expect(dictateHint('finishing', true, true)).toBe('Inserting…');
  });

  it('is quiet when idle', () => {
    expect(dictateHint('idle', true, false)).toBe('');
  });
});

describe('listeningCopy', () => {
  it('says listening before any words', () => {
    expect(listeningCopy(true)).toEqual({ text: 'Listening…', note: null });
  });

  it('adds the model line while the weights are still loading', () => {
    expect(listeningCopy(false)).toEqual({
      text: 'Listening…',
      note: 'Loading speech model…',
    });
  });
});

describe('outcomeMessage', () => {
  it('names each result the pill keeps on screen', () => {
    expect(outcomeMessage('pasted', 'extra')).toBe('Inserted');
    expect(outcomeMessage('copied', null)).toBe('Copied: the window changed');
    expect(outcomeMessage('needsPermission', null)).toBe('Copied. Allow pasting in Settings');
    expect(outcomeMessage('error', 'No microphone')).toBe('No microphone');
  });

  it('shows nothing new when the hold was empty or cancelled', () => {
    expect(outcomeMessage('empty', null)).toBeNull();
    expect(outcomeMessage('cancelled', 'ignored')).toBeNull();
  });

  it('stays quiet on an error that has no message', () => {
    expect(outcomeMessage('error', null)).toBeNull();
    expect(outcomeMessage('error', '  ')).toBeNull();
  });
});

describe('smoothLevel', () => {
  it('rises faster than it falls and stays inside 0..1', () => {
    const up = smoothLevel(0, 1);
    const downStep = 1 - smoothLevel(1, 0);
    expect(up).toBeCloseTo(0.55);
    expect(downStep).toBeCloseTo(0.28);
    expect(up).toBeGreaterThan(downStep);
    expect(smoothLevel(0, 5)).toBeLessThanOrEqual(1);
    expect(smoothLevel(1, -3)).toBeGreaterThanOrEqual(0);
  });

  it('treats a bad sample as silence', () => {
    expect(smoothLevel(0, Number.NaN)).toBe(0);
    expect(smoothLevel(0.5, Number.POSITIVE_INFINITY)).toBeCloseTo(0.5 * 0.72);
  });
});
