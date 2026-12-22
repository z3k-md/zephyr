/** Follows a press on an element until the pointer lets go, even off the element: `onMove`
 *  for each move, then `onEnd` once. Call it from the `pointerdown` handler. Returns what
 *  stops following early, without `onEnd`. */
export function capturePointer(
  event: PointerEvent,
  onMove: (move: PointerEvent) => void,
  onEnd?: () => void
): () => void {
  const element = event.currentTarget as HTMLElement;
  element.setPointerCapture(event.pointerId);
  const stop = () => {
    element.removeEventListener('pointermove', onMove);
    element.removeEventListener('pointerup', end);
    element.removeEventListener('pointercancel', end);
  };
  const end = () => {
    stop();
    onEnd?.();
  };
  element.addEventListener('pointermove', onMove);
  element.addEventListener('pointerup', end);
  element.addEventListener('pointercancel', end);
  return stop;
}
