import { afterEach, describe, expect, it, vi } from 'vitest';
import { ref } from 'vue';
import { LIGHT_SCHEME, useLightSwatches } from './themes';

/** A stand-in OS color scheme that can change while the page is open. */
function stubScheme(light: boolean) {
  let changed: ((event: { matches: boolean }) => void) | null = null;
  vi.stubGlobal('window', {
    matchMedia: (query: string) => ({
      matches: query === LIGHT_SCHEME && light,
      addEventListener: (_: string, listener: typeof changed) => (changed = listener),
    }),
  });
  return (nowLight: boolean) => changed?.({ matches: nowLight });
}

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('the palette swatches', () => {
  it.each([
    ['light', false, true],
    ['dark', true, false],
    ['system', true, true],
    ['system', false, false],
    [undefined, true, false],
  ] as const)('in %s mode, with the OS light: %s, show light tints: %s', (mode, os, light) => {
    stubScheme(os);
    expect(useLightSwatches(() => mode).lightSwatches.value).toBe(light);
  });

  it('follow the OS and the saved mode as they change', () => {
    const turnOs = stubScheme(false);
    const mode = ref<string | undefined>('system');
    const { osLight, lightSwatches } = useLightSwatches(() => mode.value);
    expect(lightSwatches.value).toBe(false);
    turnOs(true);
    expect(osLight.value).toBe(true);
    expect(lightSwatches.value).toBe(true);
    mode.value = 'dark';
    expect(lightSwatches.value).toBe(false);
  });
});
