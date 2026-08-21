export interface WprEnergyPhaseWindow {
  readonly startedUnixMs: number;
  readonly endedUnixMs: number;
}

export interface WprEnergySummaryInput {
  readonly csvDocuments: ReadonlyArray<string>;
  readonly targetProcessIds: ReadonlyArray<number>;
  readonly traceStartedUnixMs: number;
  readonly phases: {
    readonly idle: WprEnergyPhaseWindow;
    readonly active: WprEnergyPhaseWindow;
  };
}

export interface WprEnergyPhaseSummary {
  readonly sampleCount: number;
  readonly energyJoules: number | null;
  readonly averageWatts: number | null;
}

export interface WprEnergySummary {
  readonly providerEventCounts: {
    readonly energyEstimationEngine: number;
    readonly powerMeterPolling: number;
  };
  readonly process: {
    readonly attributionAvailable: boolean;
    readonly idle: WprEnergyPhaseSummary;
    readonly active: WprEnergyPhaseSummary;
    readonly activeMinusIdleWatts: number | null;
  };
  readonly system: {
    readonly measurementAvailable: boolean;
    readonly idle: WprEnergyPhaseSummary;
    readonly active: WprEnergyPhaseSummary;
    readonly activeMinusIdleWatts: number | null;
  };
  readonly energyGateClosed: boolean;
}

export function summarizeWprEnergy(input: WprEnergySummaryInput): WprEnergySummary;
