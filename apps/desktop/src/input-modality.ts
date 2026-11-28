/**
 * Remembers whether the user last acted with the keyboard or a pointer.
 *
 * Programmatic camera moves started from the keyboard (shortcuts, the command
 * palette) land instantly: an action repeated many times a day should not make
 * the user wait for a flight. Pointer-started moves keep their motion.
 */
export type InputModality = 'keyboard' | 'pointer';

export interface InputModalityTracker {
  readonly current: () => InputModality;
  readonly observe: (eventType: string) => void;
}

export function createInputModalityTracker(initial: InputModality = 'pointer'): InputModalityTracker {
  let modality = initial;
  return {
    current: () => modality,
    observe: (eventType) => {
      if (eventType === 'keydown') modality = 'keyboard';
      else if (eventType === 'pointerdown' || eventType === 'wheel') modality = 'pointer';
    },
  };
}

const sharedTracker = createInputModalityTracker();

export function installInputModalityTracking(target: Pick<Window, 'addEventListener'> = window): void {
  for (const eventType of ['keydown', 'pointerdown', 'wheel'] as const) {
    target.addEventListener(eventType, () => sharedTracker.observe(eventType), {
      capture: true,
      passive: true,
    });
  }
}

export function lastInputWasKeyboard(): boolean {
  return sharedTracker.current() === 'keyboard';
}
