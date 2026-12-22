import { beforeAll, beforeEach, describe, expect, it, vi } from 'vitest';

// The worker's side of the live link: what it does and answers when Zephyr asks it to focus a tab.
const tabs = [];
const chrome = {
  tabs: {
    query: vi.fn(async (filter) => tabs.filter((tab) => !filter.audible || tab.audible)),
    update: vi.fn(async () => undefined),
    remove: vi.fn(async () => undefined),
  },
  windows: { update: vi.fn(async () => undefined) },
  runtime: {
    getURL: (path) => `chrome-extension://zephyr/${path}`,
    onStartup: { addListener: () => undefined },
    onInstalled: { addListener: () => undefined },
  },
  alarms: { create: () => undefined, onAlarm: { addListener: () => undefined } },
  storage: { session: { get: async () => ({}), set: async () => undefined } },
  webNavigation: { onBeforeNavigate: { addListener: () => undefined } },
};

let socket;
class FakeSocket {
  static OPEN = 1;
  readyState = 1;
  sent = [];
  constructor() {
    socket = this;
  }
  send(data) {
    this.sent.push(JSON.parse(data));
  }
}

async function ask(message) {
  socket.sent = [];
  socket.onmessage({ data: JSON.stringify(message) });
  await new Promise((resolve) => setTimeout(resolve, 0));
  return socket.sent;
}

beforeAll(async () => {
  vi.stubGlobal('chrome', chrome);
  vi.stubGlobal('WebSocket', FakeSocket);
  await import('./background.js');
});

beforeEach(() => {
  tabs.length = 0;
  vi.clearAllMocks();
});

describe('focus', () => {
  it('brings the most recent tab on the page to the front', async () => {
    tabs.push(
      { id: 1, windowId: 10, url: 'https://example.com/a', lastAccessed: 1 },
      { id: 2, windowId: 20, url: 'https://example.com/a#top', lastAccessed: 2 },
      { id: 3, windowId: 30, url: 'https://other.test/', lastAccessed: 3 }
    );
    expect(await ask({ type: 'focus', id: 7, url: 'https://example.com/a' })).toEqual([
      { type: 'focused', id: 7, found: true },
    ]);
    expect(chrome.tabs.update).toHaveBeenCalledWith(2, { active: true });
    expect(chrome.windows.update).toHaveBeenCalledWith(20, { focused: true });
  });

  it('answers not found when no tab is on the page', async () => {
    tabs.push({ id: 1, windowId: 10, url: 'https://other.test/' });
    expect(await ask({ type: 'focus', id: 8, url: 'https://example.com/a' })).toEqual([
      { type: 'focused', id: 8, found: false },
    ]);
    expect(chrome.tabs.update).not.toHaveBeenCalled();
  });

  it('answers not found when the browser call fails', async () => {
    tabs.push({ id: 1, windowId: 10, url: 'https://example.com/a' });
    chrome.windows.update.mockRejectedValueOnce(new Error('gone'));
    expect(await ask({ type: 'focus', id: 9, url: 'https://example.com/a' })).toEqual([
      { type: 'focused', id: 9, found: false },
    ]);
  });
});

describe('focusPlaying', () => {
  it('prefers the audible tab whose title has the track', async () => {
    tabs.push(
      { id: 1, windowId: 10, title: 'Podcast', audible: true, lastAccessed: 5 },
      { id: 2, windowId: 20, title: 'Song Name - Artist', audible: true, lastAccessed: 1 }
    );
    expect(await ask({ type: 'focusPlaying', id: 1, title: 'song name' })).toEqual([
      { type: 'focused', id: 1, found: true },
    ]);
    expect(chrome.tabs.update).toHaveBeenCalledWith(2, { active: true });
    expect(chrome.windows.update).toHaveBeenCalledWith(20, { focused: true });
  });

  it('falls back to a silent tab with the title while the song is paused', async () => {
    tabs.push({ id: 4, windowId: 40, title: 'Song Name', audible: false });
    expect(await ask({ type: 'focusPlaying', id: 2, title: 'Song Name' })).toEqual([
      { type: 'focused', id: 2, found: true },
    ]);
    expect(chrome.tabs.update).toHaveBeenCalledWith(4, { active: true });
  });

  it('answers not found when nothing is playing', async () => {
    tabs.push({ id: 4, windowId: 40, title: 'Inbox' });
    expect(await ask({ type: 'focusPlaying', id: 3, title: 'Song Name' })).toEqual([
      { type: 'focused', id: 3, found: false },
    ]);
  });
});

it('answers a ping and ignores unknown messages', async () => {
  expect(await ask({ type: 'ping' })).toEqual([{ type: 'pong' }]);
  expect(await ask({ type: 'nope', id: 1 })).toEqual([]);
});
