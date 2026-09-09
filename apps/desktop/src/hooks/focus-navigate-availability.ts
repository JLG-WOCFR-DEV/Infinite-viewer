export interface FocusNavigateAvailability {
  readonly canPrevious: boolean;
  readonly canNext: boolean;
}

export interface FocusNavigateAvailabilityInput {
  readonly session: FocusNavigateAvailability | null;
  readonly activePosition: number | null;
  readonly activeTotal: number;
}

export function resolveFocusNavigateAvailability(
  input: FocusNavigateAvailabilityInput,
): FocusNavigateAvailability {
  if (input.session) return input.session;
  if (input.activePosition === null) {
    return { canPrevious: false, canNext: false };
  }
  return {
    canPrevious: input.activePosition > 0,
    canNext: input.activePosition < Math.max(input.activeTotal - 1, 0),
  };
}
