import { getCurrentScope, nextTick, ref, watch } from 'vue';
import { barShown } from '../visibility';

/**
 * Whether a view in the bar is on screen, for the readings it refreshes: on once it has
 * mounted with the bar showing, off while the bar is hidden. `onShow` runs each time it
 * turns on, `onHide` each time it turns off.
 *
 * It follows the bar only once the bar has settled (after the render), so a view the bar
 * closes as it opens fresh is gone before it would refresh.
 */
export function useViewShown(onShow?: () => void, onHide?: () => void) {
  const shown = ref(false);
  const scope = getCurrentScope();
  function follow(now: boolean) {
    if (now === shown.value || scope?.active === false) return;
    (now ? onShow : onHide)?.();
    shown.value = now;
  }
  watch(barShown, follow, { flush: 'post' });
  // After the render that mounts the view, not during its setup.
  void nextTick(() => follow(barShown.value));
  return shown;
}
