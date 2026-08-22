export interface WprEnergyPhaseWindow {
  readonly startedUnixMs: number;
  readonly endedUnixMs: number;
}

export interface WprProcessSnapshot {
  readonly processes: ReadonlyArray<{ readonly processId: number; readonly name: string }>;
  readonly sameNameIsolation: boolean;
}

export interface WprEnergySummaryInput {
  readonly csvDocuments: ReadonlyArray<string>;
  readonly processSnapshot: WprProcessSnapshot;
  readonly traceStartedUnixMs: number;
  readonly phases: {
    readonly idle: WprEnergyPhaseWindow;
    readonly active: WprEnergyPhaseWindow;
  };
}

export interface WprEnergyPhaseSummary {
  readonly sampleCount: number;
  readonly meterCount: number;
  readonly measuredDurationMs: number | null;
  readonly energyJoules: number | null;
  readonly averageWatts: number | null;
}

export interface WprEnergySummary {
  readonly providerEventCounts: {
    readonly energyEstimationEngine: number;
    readonly powerMeterPolling: number;
  };
  readonly process: {
    readonly attributionAvailable: false;
    readonly attributionBasis: 'app-name-only';
    readonly candidateEventCount: number;
    readonly sameNameIsolation: boolean;
    readonly idle: WprEnergyPhaseSummary;
    readonly active: WprEnergyPhaseSummary;
    readonly activeMinusIdleWatts: null;
  };
  readonly system: {
    readonly measurementAvailable: boolean;
    readonly unit: 'picowatt-hours';
    readonly idle: WprEnergyPhaseSummary;
    readonly active: WprEnergyPhaseSummary;
    readonly activeMinusIdleWatts: number | null;
  };
  readonly energyGateClosed: false;
}

export function summarizeWprEnergy(input: WprEnergySummaryInput): WprEnergySummary;
