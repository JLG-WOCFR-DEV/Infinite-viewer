/** Plain mouse wheel in Photo, Compare and Canvas. */
export type WheelAction = 'zoom' | 'scroll';

export const WHEEL_ACTIONS = ['zoom', 'scroll'] as const satisfies ReadonlyArray<WheelAction>;

export const WHEEL_ACTION_LABELS: Record<WheelAction, string> = {
  zoom: 'Zoom',
  scroll: 'Défilement',
};

export function wheelActionPreference(value: unknown): WheelAction {
  return value === 'scroll' ? 'scroll' : 'zoom';
}
