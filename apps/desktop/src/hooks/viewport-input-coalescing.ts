import type { ViewportInputEvent } from '@infinite-viewer/contracts';

/**
 * Collapses high-frequency input without crossing semantic boundaries such as
 * pointer down/up. The resulting batch preserves gesture order while reducing
 * pointer, wheel and pinch traffic to at most one event of each consecutive
 * kind per display frame.
 */
export function appendCoalescedViewportInput(
  pending: ReadonlyArray<ViewportInputEvent>,
  event: ViewportInputEvent,
): Array<ViewportInputEvent> {
  const next = [...pending];
  const previous = next.at(-1);
  if (!previous || previous.type !== event.type) {
    next.push(event);
    return next;
  }

  switch (event.type) {
    case 'pointerMove':
      if (previous.type === 'pointerMove') {
        next[next.length - 1] = {
          ...event,
          dtMs: previous.dtMs + event.dtMs,
        };
      }
      break;
    case 'scrollPan':
      if (previous.type === 'scrollPan') {
        next[next.length - 1] = {
          type: 'scrollPan',
          deltaX: previous.deltaX + event.deltaX,
          deltaY: previous.deltaY + event.deltaY,
        };
      }
      break;
    case 'zoom':
      if (previous.type === 'zoom') {
        next[next.length - 1] = {
          ...event,
          deltaLog2: previous.deltaLog2 + event.deltaLog2,
        };
      }
      break;
    case 'tick':
      if (previous.type === 'tick') {
        next[next.length - 1] = {
          type: 'tick',
          dtMs: previous.dtMs + event.dtMs,
        };
      }
      break;
    case 'pointerHover':
      // Only the latest hover position matters.
      next[next.length - 1] = event;
      break;
    case 'pointerLeave':
      break;
    case 'pointerDown':
    case 'pointerUp':
      next.push(event);
      break;
  }

  return next;
}

export function coalesceViewportInputEvents(
  events: ReadonlyArray<ViewportInputEvent>,
): Array<ViewportInputEvent> {
  return events.reduce<Array<ViewportInputEvent>>(appendCoalescedViewportInput, []);
}
