import type {
  ViewportCanvasPositionCommit,
  ViewportCanvasSelectionCommit,
  ViewportCropUpdate,
  ViewportInputEvent,
  ViewportSyncResult,
  ViewportBoardContext,
  BoardGestureResult,
} from '@infinite-viewer/contracts';
import { useCallback, useEffect, useRef, type RefObject } from 'react';

import { createBoardGestureRunner } from './board-gesture-runner';
import { applyViewportInput } from '../services/viewport-service';
import { type WheelAction } from '../wheel-action-model';
import { appendCoalescedViewportInput } from './viewport-input-coalescing';

const DRAG_THRESHOLD_CSS_PX = 4;
const MAX_POINTER_DT_MS = 50;
const RENDERER_REPORT_INTERVAL_MS = 250;
const WHEEL_ZOOM_LOG2_PER_PIXEL = 0.0025;

export function wheelZoomDeltaLog2(deltaY: number, sensitivity: number): number {
  const boundedSensitivity = Math.min(Math.max(sensitivity, 0.5), 2);
  return Math.max(Math.min(-deltaY * WHEEL_ZOOM_LOG2_PER_PIXEL * boundedSensitivity, 0.5), -0.5);
}

export type PointerWheelMode = 'auto' | 'mouse' | 'trackpad';

export type { WheelAction } from '../wheel-action-model';

export interface WheelGestureInput {
  readonly ctrlKey: boolean;
  readonly deltaX: number;
  readonly deltaY: number;
  readonly deltaMode: number;
}

export function classifyWheelGesture(
  event: WheelGestureInput,
  mode: PointerWheelMode = 'auto',
): 'zoom' | 'pan' {
  if (mode === 'mouse') return 'zoom';
  if (event.ctrlKey) return 'zoom';
  if (mode === 'trackpad') return 'pan';
  if (event.deltaMode === 1 || event.deltaMode === 2) return 'zoom';
  const absX = Math.abs(event.deltaX);
  const absY = Math.abs(event.deltaY);
  if (absX > 0 && absY > 0) return 'pan';
  if (absX === 0 && absY > 0 && absY % 120 === 0) return 'zoom';
  if (absX === 0 && Number.isInteger(event.deltaY) && absY >= 40) return 'zoom';
  return 'pan';
}

/**
 * Zoom mode keeps the current device reading: a notched wheel zooms, a two-finger
 * trackpad pans. Scroll mode turns that wheel into a pan. Ctrl or a pinch still zooms.
 * The grid always scrolls, because its zoom is the separate thumbnail-size control.
 */
export function resolveWheelGesture(
  event: WheelGestureInput,
  action: WheelAction,
  layoutMode: 'grid' | 'canvas' | 'compare' | 'focus',
  device: PointerWheelMode = 'auto',
): 'zoom' | 'pan' {
  if (event.ctrlKey) return 'zoom';
  if (layoutMode === 'grid' || action === 'scroll') return 'pan';
  return classifyWheelGesture(event, device);
}

interface ViewportInputOptions {
  readonly targetRef: RefObject<HTMLElement | null>;
  readonly boardContext?: ViewportBoardContext | null;
  readonly onBoardGestureCommit?: ((result: BoardGestureResult) => void) | undefined;
  readonly onBoardGestureBusy?: (() => void) | undefined;
  readonly onBoardGestureBegin?: (() => () => void) | undefined;
  readonly onBoardGestureError?:
    | ((retry: (() => Promise<void>) | null, cancel: () => Promise<void>, cause?: unknown) => void)
    | undefined;
  readonly enabled?: boolean;
  readonly cropEditing?: boolean;
  readonly colorPicking?: boolean;
  readonly zoomSensitivity?: number;
  readonly pointerWheelMode?: PointerWheelMode;
  readonly wheelAction?: WheelAction;
  readonly layoutMode?: 'grid' | 'canvas' | 'compare' | 'focus';
  readonly onCropChange?: (update: ViewportCropUpdate) => void;
  readonly onCanvasPositionChange?: (commit: ViewportCanvasPositionCommit) => void;
  readonly onCanvasSelectionChange?: (commit: ViewportCanvasSelectionCommit) => void;
  readonly onCanvasMarqueeChange?: (rect: readonly [number, number, number, number] | null) => void;
  readonly onRendererStateChange: (result: ViewportSyncResult) => void;
}

interface WebKitGestureEvent extends Event {
  readonly scale?: number;
  readonly clientX?: number;
  readonly clientY?: number;
}

interface ViewportInputBridge {
  readonly consumeSuppressedClick: () => boolean;
}

function relativeViewportPoint(
  element: HTMLElement,
  clientX: number,
  clientY: number,
): { x: number; y: number } {
  const rect = element.getBoundingClientRect();
  return {
    x: Math.max(clientX - rect.left, 0),
    y: Math.max(clientY - rect.top, 0),
  };
}

function wheelDeltaPixels(event: WheelEvent, viewportHeight: number): [number, number] {
  const factor = event.deltaMode === 1 ? 16 : event.deltaMode === 2 ? Math.max(viewportHeight, 1) : 1;
  return [event.deltaX * factor, event.deltaY * factor];
}

export function useViewportInput({
  targetRef,
  boardContext = null,
  onBoardGestureCommit,
  onBoardGestureBusy,
  onBoardGestureBegin,
  onBoardGestureError,
  enabled = true,
  cropEditing = false,
  colorPicking = false,
  zoomSensitivity = 1,
  pointerWheelMode = 'auto',
  wheelAction = 'zoom',
  layoutMode = 'focus',
  onCropChange,
  onCanvasPositionChange,
  onCanvasSelectionChange,
  onCanvasMarqueeChange,
  onRendererStateChange,
}: ViewportInputOptions): ViewportInputBridge {
  const suppressClickRef = useRef(false);
  const rendererCallbackRef = useRef(onRendererStateChange);
  const cropCallbackRef = useRef(onCropChange);
  const canvasPositionCallbackRef = useRef(onCanvasPositionChange);
  const canvasSelectionCallbackRef = useRef(onCanvasSelectionChange);
  const canvasMarqueeCallbackRef = useRef(onCanvasMarqueeChange);

  useEffect(() => {
    rendererCallbackRef.current = onRendererStateChange;
    cropCallbackRef.current = onCropChange;
    canvasPositionCallbackRef.current = onCanvasPositionChange;
    canvasSelectionCallbackRef.current = onCanvasSelectionChange;
    canvasMarqueeCallbackRef.current = onCanvasMarqueeChange;
  }, [
    onCanvasMarqueeChange,
    onCanvasPositionChange,
    onCanvasSelectionChange,
    onCropChange,
    onRendererStateChange,
  ]);

  useEffect(() => {
    const element = targetRef.current;
    if (!element || !enabled) return undefined;

    const boardRunner = boardContext
      ? createBoardGestureRunner({
          context: boardContext,
          onCommit: (result) => onBoardGestureCommit?.(result),
          onBusy: () => onBoardGestureBusy?.(),
          onBegin: () => onBoardGestureBegin?.(),
          onError: (retry, cancel, cause) => onBoardGestureError?.(retry, cancel, cause),
        })
      : null;
    let cancelled = false;
    let animationFrame: number | null = null;
    let inFlight = false;
    let pendingEvents: Array<ViewportInputEvent> = [];
    let activePointerId: number | null = null;
    let pointerStartedAt: { x: number; y: number } | null = null;
    let lastPointerTimestamp = 0;
    let previousGestureScale = 1;
    let gestureActive = false;
    let lastRendererReport = 0;

    const scheduleFlush = () => {
      if (animationFrame !== null || cancelled) return;
      animationFrame = requestAnimationFrame(() => {
        animationFrame = null;
        if (inFlight || pendingEvents.length === 0 || cancelled) return;

        const events = pendingEvents;
        pendingEvents = [];
        inFlight = true;
        const forceRendererReport = events.some((event) => event.type === 'pointerUp');
        void applyViewportInput({ events })
          .then((result) => {
            if (cancelled) return;
            if (result.cropUpdate) cropCallbackRef.current?.(result.cropUpdate);
            if (result.canvasPositionCommit) {
              canvasPositionCallbackRef.current?.(result.canvasPositionCommit);
            }
            if (result.canvasSelectionCommit) {
              canvasSelectionCallbackRef.current?.(result.canvasSelectionCommit);
            }
            canvasMarqueeCallbackRef.current?.(result.canvasMarquee);
            const now = performance.now();
            if (forceRendererReport || now - lastRendererReport >= RENDERER_REPORT_INTERVAL_MS) {
              lastRendererReport = now;
              rendererCallbackRef.current(result.viewport);
            }
          })
          .catch((error: unknown) => {
            if (!cancelled) console.error('Viewport input failed', error);
          })
          .finally(() => {
            inFlight = false;
            if (pendingEvents.length > 0) scheduleFlush();
          });
      });
    };

    const enqueue = (event: ViewportInputEvent) => {
      pendingEvents = appendCoalescedViewportInput(pendingEvents, event);
      scheduleFlush();
    };

    const handlePointerDown = (event: PointerEvent) => {
      if (event.button !== 0 && event.button !== 1) return;
      if (boardRunner && activePointerId !== null) return;
      if (colorPicking && event.button === 0) {
        element.focus({ preventScroll: true });
        return;
      }
      event.preventDefault();
      element.focus({ preventScroll: true });
      activePointerId = event.pointerId;
      pointerStartedAt = { x: event.clientX, y: event.clientY };
      lastPointerTimestamp = performance.now();
      suppressClickRef.current = false;
      element.style.cursor = 'grabbing';
      try {
        element.setPointerCapture(event.pointerId);
      } catch {
        // Pointer capture is an optimization; the window-level listeners still finish the gesture.
      }
      const point = relativeViewportPoint(element, event.clientX, event.clientY);
      if (boardRunner)
        boardRunner.enqueue({
          type: 'begin',
          ...point,
          pan: event.button === 1,
          selectionMode: event.metaKey || event.ctrlKey ? 'toggle' : event.shiftKey ? 'add' : 'replace',
        });
      else enqueue({ type: 'pointerDown', ...point });
    };

    const handlePointerMove = (event: PointerEvent) => {
      if (activePointerId !== event.pointerId) return;
      const now = performance.now();
      const dtMs = Math.min(Math.max(now - lastPointerTimestamp, 0), MAX_POINTER_DT_MS);
      lastPointerTimestamp = now;
      const point = relativeViewportPoint(element, event.clientX, event.clientY);
      if (boardRunner) {
        const rect = element.getBoundingClientRect();
        boardRunner.enqueue({
          type: 'update',
          x: event.clientX - rect.left,
          y: event.clientY - rect.top,
          dtMs,
        });
      } else enqueue({ type: 'pointerMove', ...point, dtMs });

      if (pointerStartedAt) {
        const distance = Math.hypot(event.clientX - pointerStartedAt.x, event.clientY - pointerStartedAt.y);
        if (distance >= DRAG_THRESHOLD_CSS_PX) suppressClickRef.current = true;
      }
    };

    const finishPointer = (event: PointerEvent, cancelledGesture: boolean) => {
      if (activePointerId !== event.pointerId) return;
      if (boardRunner && !cancelledGesture && pointerStartedAt) {
        const distance = Math.hypot(event.clientX - pointerStartedAt.x, event.clientY - pointerStartedAt.y);
        if (distance >= DRAG_THRESHOLD_CSS_PX) suppressClickRef.current = true;
      }
      activePointerId = null;
      pointerStartedAt = null;
      element.style.cursor = cropEditing || colorPicking ? 'crosshair' : 'grab';
      try {
        element.releasePointerCapture(event.pointerId);
      } catch {
        // The pointer may already have been released by the platform.
      }
      if (boardRunner) {
        if (!cancelledGesture) {
          const rect = element.getBoundingClientRect();
          boardRunner.enqueue({
            type: 'update',
            x: event.clientX - rect.left,
            y: event.clientY - rect.top,
            dtMs: 0,
          });
        }
        boardRunner.enqueue({ type: cancelledGesture ? 'cancel' : 'end' });
      } else enqueue({ type: 'pointerUp' });
      if (cancelledGesture) suppressClickRef.current = boardRunner !== null;
    };

    const handlePointerUp = (event: PointerEvent) => finishPointer(event, false);
    const handlePointerCancel = (event: PointerEvent) => finishPointer(event, true);
    const outsideSurface = (event: PointerEvent) =>
      !(event.target instanceof Node && element.contains(event.target));
    const handleOutsideMove = (event: PointerEvent) => {
      if (outsideSurface(event)) handlePointerMove(event);
    };
    const handleOutsideUp = (event: PointerEvent) => {
      if (outsideSurface(event)) handlePointerUp(event);
    };
    const handleOutsideCancel = (event: PointerEvent) => {
      if (outsideSurface(event)) handlePointerCancel(event);
    };
    const cancelBoardPointer = () => {
      if (!boardRunner || activePointerId === null) return;
      const pointerId = activePointerId;
      activePointerId = null;
      pointerStartedAt = null;
      suppressClickRef.current = true;
      element.style.cursor = 'grab';
      try {
        element.releasePointerCapture(pointerId);
      } catch {
        /* Capture may already be lost. */
      }
      boardRunner.enqueue({ type: 'cancel' });
    };
    const handleGestureKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape' && activePointerId !== null && boardRunner) {
        if (event.target instanceof Node && element.contains(event.target)) {
          event.preventDefault();
          event.stopPropagation();
        }
        cancelBoardPointer();
      }
    };
    const handleFocusChange = (event: FocusEvent) => {
      if (event.target instanceof Node && !element.contains(event.target)) cancelBoardPointer();
    };

    const handleWheel = (event: WheelEvent) => {
      cancelBoardPointer();
      event.preventDefault();
      const [deltaX, deltaY] = wheelDeltaPixels(event, element.clientHeight);
      if (resolveWheelGesture(event, wheelAction, layoutMode, pointerWheelMode) === 'zoom') {
        if (gestureActive && event.ctrlKey) return;
        const point = relativeViewportPoint(element, event.clientX, event.clientY);
        enqueue({
          type: 'zoom',
          ...point,
          deltaLog2: wheelZoomDeltaLog2(deltaY, zoomSensitivity),
        });
        return;
      }

      enqueue({
        type: 'scrollPan',
        deltaX: -deltaX,
        deltaY: -deltaY,
      });
    };

    const handleGestureStart = (event: Event) => {
      cancelBoardPointer();
      event.preventDefault();
      gestureActive = true;
      previousGestureScale = Math.max((event as WebKitGestureEvent).scale ?? 1, 0.000_1);
    };

    const handleGestureChange = (event: Event) => {
      event.preventDefault();
      const gesture = event as WebKitGestureEvent;
      const scale = Math.max(gesture.scale ?? previousGestureScale, 0.000_1);
      const rect = element.getBoundingClientRect();
      const clientX = gesture.clientX ?? rect.left + rect.width * 0.5;
      const clientY = gesture.clientY ?? rect.top + rect.height * 0.5;
      const point = relativeViewportPoint(element, clientX, clientY);
      enqueue({
        type: 'zoom',
        ...point,
        deltaLog2: Math.log2(scale / previousGestureScale) * zoomSensitivity,
      });
      previousGestureScale = scale;
    };

    const handleGestureEnd = (event: Event) => {
      event.preventDefault();
      previousGestureScale = 1;
      gestureActive = false;
    };

    element.style.cursor = cropEditing || colorPicking ? 'crosshair' : 'grab';
    element.addEventListener('pointerdown', handlePointerDown);
    element.addEventListener('pointermove', handlePointerMove);
    element.addEventListener('pointerup', handlePointerUp);
    element.addEventListener('pointercancel', handlePointerCancel);
    element.addEventListener('lostpointercapture', handlePointerCancel);
    if (boardRunner) {
      window.addEventListener('keydown', handleGestureKey, true);
      window.addEventListener('blur', cancelBoardPointer);
      window.addEventListener('focusin', handleFocusChange);
      window.addEventListener('pointermove', handleOutsideMove);
      window.addEventListener('pointerup', handleOutsideUp);
      window.addEventListener('pointercancel', handleOutsideCancel);
    }
    element.addEventListener('wheel', handleWheel, { passive: false });
    element.addEventListener('gesturestart', handleGestureStart, { passive: false });
    element.addEventListener('gesturechange', handleGestureChange, { passive: false });
    element.addEventListener('gestureend', handleGestureEnd, { passive: false });
    element.addEventListener('gesturecancel', handleGestureEnd, { passive: false });

    return () => {
      cancelled = true;
      boardRunner?.dispose();
      element.style.cursor = '';
      element.removeEventListener('pointerdown', handlePointerDown);
      element.removeEventListener('pointermove', handlePointerMove);
      element.removeEventListener('pointerup', handlePointerUp);
      element.removeEventListener('pointercancel', handlePointerCancel);
      element.removeEventListener('lostpointercapture', handlePointerCancel);
      if (boardRunner) {
        window.removeEventListener('keydown', handleGestureKey, true);
        window.removeEventListener('blur', cancelBoardPointer);
        window.removeEventListener('focusin', handleFocusChange);
        window.removeEventListener('pointermove', handleOutsideMove);
        window.removeEventListener('pointerup', handleOutsideUp);
        window.removeEventListener('pointercancel', handleOutsideCancel);
      }
      element.removeEventListener('wheel', handleWheel);
      element.removeEventListener('gesturestart', handleGestureStart);
      element.removeEventListener('gesturechange', handleGestureChange);
      element.removeEventListener('gestureend', handleGestureEnd);
      element.removeEventListener('gesturecancel', handleGestureEnd);
      if (animationFrame !== null) cancelAnimationFrame(animationFrame);
    };
  }, [
    boardContext,
    onBoardGestureCommit,
    onBoardGestureBusy,
    onBoardGestureBegin,
    onBoardGestureError,
    colorPicking,
    cropEditing,
    enabled,
    layoutMode,
    pointerWheelMode,
    targetRef,
    wheelAction,
    zoomSensitivity,
  ]);

  const consumeSuppressedClick = useCallback(() => {
    if (!suppressClickRef.current) return false;
    suppressClickRef.current = false;
    return true;
  }, []);

  return { consumeSuppressedClick };
}
