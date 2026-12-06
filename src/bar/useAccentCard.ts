// The accent card: "i accent", "accents e". It shows the letter's variants in a lowercase
// and an uppercase row. A digit copies that variant from the chosen row, Tab steps along
// it, up and down switch rows, and Enter copies the one picked.

import { computed, ref, watch, type Ref } from 'vue';
import { hideBar } from '../api';
import { isMac } from '../keys';
import { accentsFor, type Accent } from './accents';

/** The digit that copies each place in a row: 1 to 9, then 0 for the tenth. */
export const ACCENT_KEYS = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'];

export interface AccentTile {
  char: string;
  /** How to type it here: the Alt code on Windows, the Option sequence on a Mac. */
  code: string;
}

export interface AccentCardModel {
  rows: AccentTile[][];
  row: number;
  index: number;
  /** "Latin small letter e with acute · U+00E9 · Alt+0233" for the one picked. */
  detail: string;
}

export function useAccentCard(ctx: {
  query: Ref<string>;
  /** The card shows on the main bar with no scope, and gives way to the ⌘K menu. */
  shown: () => boolean;
  menuOpen: Ref<boolean>;
  notice: Ref<string | null>;
}) {
  const { query, menuOpen, notice } = ctx;
  const answer = computed(() => (ctx.shown() && !menuOpen.value ? accentsFor(query.value) : null));
  const rows = computed((): Accent[][] => {
    const found = answer.value;
    if (!found) return [];
    return [
      found.upperFirst ? found.upper : found.lower,
      found.upperFirst ? found.lower : found.upper,
    ].filter((row) => row.length > 0);
  });
  const rowIndex = ref(0);
  const index = ref(0);

  watch(
    () => (answer.value ? query.value.trim().toLowerCase() : ''),
    () => {
      rowIndex.value = 0;
      index.value = 0;
    }
  );

  const picked = computed(() => rows.value[rowIndex.value]?.[index.value] ?? null);

  const card = computed((): AccentCardModel | null => {
    const accent = picked.value;
    if (!accent) return null;
    return {
      rows: rows.value.map((row) => row.map((each) => ({ char: each.char, code: codeFor(each) }))),
      row: rowIndex.value,
      index: index.value,
      detail: [accent.name, accent.unicode, typing(accent)].filter(Boolean).join(' · '),
    };
  });

  /** Tab on the card: the next variant in the row (Shift+Tab, the one before). */
  function stepAccent(by: 1 | -1) {
    const count = rows.value[rowIndex.value]?.length ?? 0;
    if (!count) return;
    index.value = (index.value + by + count) % count;
  }

  /** Up or down on the card: the other case, at the same place where it has one. */
  function stepCase(by: 1 | -1) {
    const count = rows.value.length;
    if (count < 2) return;
    rowIndex.value = (rowIndex.value + by + count) % count;
    index.value = Math.min(index.value, rows.value[rowIndex.value].length - 1);
  }

  /** The place in the chosen row a digit key names, or null when there's none there. */
  function placeFor(key: string): number | null {
    const at = ACCENT_KEYS.indexOf(key);
    return at >= 0 && at < (rows.value[rowIndex.value]?.length ?? 0) ? at : null;
  }

  /** Copies the variant at `at` in `row` (the chosen one by default) and closes the bar. The
   *  text stays, so reopening within the resume time (Settings > General) finds the card
   *  again with the copied letter picked. */
  async function copyAccent(at = index.value, row = rowIndex.value) {
    const accent = rows.value[row]?.[at];
    if (!accent) return;
    try {
      await navigator.clipboard.writeText(accent.char);
      rowIndex.value = row;
      index.value = at;
      await hideBar();
    } catch {
      notice.value = "Couldn't copy it";
    }
  }

  return { card, stepAccent, stepCase, placeFor, copyAccent };
}

function codeFor(accent: Accent): string {
  if (isMac) return accent.option ?? accent.unicode;
  return accent.alt ? `Alt ${accent.alt}` : accent.unicode;
}

function typing(accent: Accent): string {
  if (isMac) return accent.option ?? '';
  return accent.alt ? `Alt+${accent.alt} on the number pad` : '';
}
