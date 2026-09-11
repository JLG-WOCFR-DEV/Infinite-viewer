export interface FocusNavigateAvailability {
  readonly canPrevious: boolean;
  readonly canNext: boolean;
}

export interface FocusNavigateAvailabilityInput {
  readonly session: FocusNavigateAvailability | null;
  readonly activePosition: number | null;
  readonly activeTotal: number;
  readonly wrap?: boolean;
}

export function resolveFocusIndex(requested: number, total: number, wrap: boolean): number | null {
  if (!Number.isFinite(requested) || total <= 0) return null;
  if (wrap) {
    return ((requested % total) + total) % total;
  }
  return Math.min(Math.max(requested, 0), total - 1);
}

export function resolveFocusNavigateAvailability(
  input: FocusNavigateAvailabilityInput,
): FocusNavigateAvailability {
  if (input.session) return input.session;
  if (input.activePosition === null) {
    return { canPrevious: false, canNext: false };
  }
  if (input.wrap && input.activeTotal > 1) {
    return { canPrevious: true, canNext: true };
  }
  return {
    canPrevious: input.activePosition > 0,
    canNext: input.activePosition < Math.max(input.activeTotal - 1, 0),
  };
}
