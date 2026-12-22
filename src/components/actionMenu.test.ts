import { describe, expect, it } from 'vitest';
import { ref } from 'vue';
import { useActionMenu, type MenuAction } from './actionMenu';

// The menu driven the way a view drives it: keys go to onKey, the list comes and goes.

function key(name: string, extra: Partial<KeyboardEvent> = {}): KeyboardEvent {
  return { key: name, code: '', preventDefault() {}, ...extra } as KeyboardEvent;
}
const menuKey = key('k', { code: 'KeyK', ctrlKey: true });

function actionLog() {
  const ran: string[] = [];
  const action = (label: string, more: Partial<MenuAction> = {}): MenuAction => ({
    label,
    run: () => ran.push(label),
    ...more,
  });
  return { ran, action };
}

describe('useActionMenu', () => {
  it('opens at the first action on ⌘K and runs the chosen one on Enter', () => {
    const { ran, action } = actionLog();
    const actions = ref([action('Copy'), action('Paste'), action('Delete')]);
    const menu = useActionMenu(() => actions.value);

    expect(menu.onKey(menuKey)).toBe(true);
    expect(menu.open.value).toBe(true);
    expect(menu.index.value).toBe(0);
    menu.onKey(key('ArrowDown'));
    menu.onKey(key('Enter'));
    expect(ran).toEqual(['Paste']);
    expect(menu.open.value).toBe(false);
  });

  it('stays shut with nothing to offer, and follows the list as it changes', () => {
    const { ran, action } = actionLog();
    const actions = ref<MenuAction[]>([]);
    const menu = useActionMenu(() => actions.value);

    menu.onKey(menuKey);
    expect(menu.open.value).toBe(false);
    actions.value = [action('Open')];
    menu.onKey(menuKey);
    expect(menu.open.value).toBe(true);
    menu.onKey(key('Enter'));
    expect(ran).toEqual(['Open']);
  });

  it('wraps the arrows among the actions that fit', () => {
    const { action } = actionLog();
    const menu = useActionMenu([action('A'), action('B'), action('C'), action('D')]);
    menu.shown.value = 2;
    menu.onKey(menuKey);
    menu.onKey(key('ArrowUp'));
    expect(menu.index.value).toBe(1);
    menu.onKey(key('ArrowDown'));
    expect(menu.index.value).toBe(0);
  });

  it('leaves a disabled action alone and keeps open what asks to', () => {
    const { ran, action } = actionLog();
    const menu = useActionMenu([
      action('Locked', { disabled: 'No' }),
      action('Again', { keepOpen: true }),
    ]);
    menu.onKey(menuKey);
    menu.onKey(key('Enter'));
    expect(ran).toEqual([]);
    expect(menu.open.value).toBe(true);
    menu.onKey(key('ArrowDown'));
    menu.onKey(key('Enter'));
    expect(ran).toEqual(['Again']);
    expect(menu.open.value).toBe(true);
  });

  it('closes on Esc, and on any other key hands it back to the view', () => {
    const { action } = actionLog();
    let escaped = 0;
    const menu = useActionMenu([action('A')], { onEscape: () => (escaped += 1) });
    menu.onKey(menuKey);
    expect(menu.onKey(key('Escape'))).toBe(true);
    expect(menu.open.value).toBe(false);
    expect(escaped).toBe(1);

    menu.onKey(menuKey);
    expect(menu.onKey(key('Shift'))).toBe(true);
    expect(menu.open.value).toBe(true);
    expect(menu.onKey(key('x'))).toBe(false);
    expect(menu.open.value).toBe(false);
  });
});
