// Setup for the Mac test run: the page reads the platform from the user agent once, as it
// loads, so this has to be in place before any test imports keys.ts.

Object.defineProperty(globalThis, 'navigator', {
  value: {
    userAgent:
      'Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko)',
  },
  configurable: true,
});
