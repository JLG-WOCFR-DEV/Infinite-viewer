const ENERGY_ESTIMATION_PROVIDER = 'microsoft-windows-energy-estimation-engine';
const ENERGY_ESTIMATION_PROVIDER_ID = 'ddcc3826-a68a-4e0d-bcfd-9c06c27c6948';
const POWER_METER_PROVIDER = 'microsoft-windows-power-meter-polling';
const POWER_METER_PROVIDER_ID = '306c4e0b-e148-543d-315b-c618eb93157c';

export function summarizeWprEnergy({ csvDocuments, targetProcessIds, traceStartedUnixMs, phases }) {
  validateInputs(csvDocuments, targetProcessIds, traceStartedUnixMs, phases);
  const targetIds = new Set(targetProcessIds);
  const processSamples = { idle: [], active: [] };
  const systemReadings = { idle: new Map(), active: new Map() };
  const providerEventCounts = { energyEstimationEngine: 0, powerMeterPolling: 0 };

  for (const document of csvDocuments) {
    for (const event of parseCsvDocument(document)) {
      const providerName = normalizedCell(event, ['providername', 'provider']);
      const providerId = normalizeProviderId(normalizedCell(event, ['providerid', 'providerguid']));
      const provider = identifyProvider(providerName, providerId);
      if (!provider) continue;
      providerEventCounts[provider] += 1;

      const timeSeconds = finiteNumber(normalizedCell(event, ['times', 'timeseconds', 'time']));
      if (timeSeconds === undefined) continue;
      const timestampUnixMs = traceStartedUnixMs + timeSeconds * 1_000;
      const phase = phaseAt(timestampUnixMs, phases);
      if (!phase) continue;

      const eventName = normalizedCell(event, ['eventname', 'event', 'opcodename', 'taskname', 'opcodetype']);
      const payload = payloadFields(event);
      if (provider === 'energyEstimationEngine' && normalizeKey(eventName).includes('energyestimate')) {
        const processId = integerValue(payload, ['targetprocessid', 'appprocessid', 'targetpid']);
        const energyMicroJoules = finitePayloadNumber(payload, [
          'energymicrojoules',
          'energyuj',
          'estimatedenergymicrojoules',
        ]);
        if (processId !== undefined && targetIds.has(processId) && energyMicroJoules !== undefined) {
          processSamples[phase].push(energyMicroJoules);
        }
      }

      if (provider === 'powerMeterPolling' && normalizeKey(eventName).includes('energymeterdata')) {
        const meterId = payloadValue(payload, ['meterid', 'powermeterid']);
        const energyMicroJoules = finitePayloadNumber(payload, [
          'energymicrojoules',
          'energyuj',
          'cumulativeenergymicrojoules',
        ]);
        if (meterId && energyMicroJoules !== undefined) {
          const readings = systemReadings[phase].get(meterId) ?? [];
          readings.push({ timestampUnixMs, energyMicroJoules });
          systemReadings[phase].set(meterId, readings);
        }
      }
    }
  }

  const processIdle = summarizeProcessPhase(processSamples.idle, phases.idle);
  const processActive = summarizeProcessPhase(processSamples.active, phases.active);
  const systemIdle = summarizeSystemPhase(systemReadings.idle, phases.idle);
  const systemActive = summarizeSystemPhase(systemReadings.active, phases.active);
  const processAttributionAvailable = processIdle !== undefined && processActive !== undefined;
  const systemMeasurementAvailable = systemIdle !== undefined && systemActive !== undefined;

  return {
    providerEventCounts,
    process: {
      attributionAvailable: processAttributionAvailable,
      idle: processIdle ?? emptyPhase(),
      active: processActive ?? emptyPhase(),
      activeMinusIdleWatts: processAttributionAvailable
        ? rounded(processActive.averageWatts - processIdle.averageWatts)
        : null,
    },
    system: {
      measurementAvailable: systemMeasurementAvailable,
      idle: systemIdle ?? emptyPhase(),
      active: systemActive ?? emptyPhase(),
      activeMinusIdleWatts: systemMeasurementAvailable
        ? rounded(systemActive.averageWatts - systemIdle.averageWatts)
        : null,
    },
    energyGateClosed: processAttributionAvailable && systemMeasurementAvailable,
  };
}

function validateInputs(csvDocuments, targetProcessIds, traceStartedUnixMs, phases) {
  if (!Array.isArray(csvDocuments) || csvDocuments.some((document) => typeof document !== 'string')) {
    throw new TypeError('WPR energy input must contain CSV documents.');
  }
  if (
    !Array.isArray(targetProcessIds) ||
    targetProcessIds.some((processId) => !Number.isInteger(processId) || processId <= 0)
  ) {
    throw new TypeError('WPR energy target process identifiers must be positive integers.');
  }
  if (!Number.isFinite(traceStartedUnixMs)) {
    throw new TypeError('WPR trace start must be a finite Unix timestamp.');
  }
  for (const phaseName of ['idle', 'active']) {
    const phase = phases?.[phaseName];
    if (
      !Number.isFinite(phase?.startedUnixMs) ||
      !Number.isFinite(phase?.endedUnixMs) ||
      phase.endedUnixMs <= phase.startedUnixMs
    ) {
      throw new TypeError(`WPR ${phaseName} phase window is invalid.`);
    }
  }
  if (phases.active.startedUnixMs < phases.idle.endedUnixMs) {
    throw new TypeError('WPR phase windows must not overlap.');
  }
}

function parseCsvDocument(source) {
  const rows = parseCsvRows(source.replace(/^\uFEFF/u, ''));
  const headers = rows.shift()?.map(normalizeKey) ?? [];
  return rows
    .filter((row) => row.some((cell) => cell.trim()))
    .map((row) => Object.fromEntries(headers.map((header, index) => [header, row[index] ?? ''])));
}

function parseCsvRows(source) {
  const rows = [];
  let row = [];
  let cell = '';
  let quoted = false;
  for (let index = 0; index < source.length; index += 1) {
    const character = source[index];
    if (quoted) {
      if (character === '"' && source[index + 1] === '"') {
        cell += '"';
        index += 1;
      } else if (character === '"') {
        quoted = false;
      } else {
        cell += character;
      }
    } else if (character === '"') {
      quoted = true;
    } else if (character === ',') {
      row.push(cell);
      cell = '';
    } else if (character === '\n') {
      row.push(cell.replace(/\r$/u, ''));
      rows.push(row);
      row = [];
      cell = '';
    } else {
      cell += character;
    }
  }
  if (quoted) throw new TypeError('WPR energy CSV contains an unterminated quoted field.');
  if (cell || row.length > 0) {
    row.push(cell.replace(/\r$/u, ''));
    rows.push(row);
  }
  return rows;
}

function payloadFields(event) {
  const payload = new Map();
  for (const [header, cell] of Object.entries(event)) {
    if (header.startsWith('field') || header === 'message' || header === 'payload') {
      const match = cell.match(/^\s*([^:=]+?)\s*[:=]\s*(.*?)\s*$/u);
      if (match) payload.set(normalizeKey(match[1]), match[2]);
    }
    if (header && cell && !payload.has(header)) payload.set(header, cell.trim());
  }
  return payload;
}

function identifyProvider(providerName, providerId) {
  const name = providerName.trim().toLowerCase();
  if (name === ENERGY_ESTIMATION_PROVIDER || providerId === ENERGY_ESTIMATION_PROVIDER_ID) {
    return 'energyEstimationEngine';
  }
  if (name === POWER_METER_PROVIDER || providerId === POWER_METER_PROVIDER_ID) {
    return 'powerMeterPolling';
  }
  return undefined;
}

function phaseAt(timestampUnixMs, phases) {
  for (const phaseName of ['idle', 'active']) {
    const phase = phases[phaseName];
    if (timestampUnixMs >= phase.startedUnixMs && timestampUnixMs <= phase.endedUnixMs) return phaseName;
  }
  return undefined;
}

function summarizeProcessPhase(samples, phase) {
  if (samples.length === 0) return undefined;
  const energyJoules = samples.reduce((total, sample) => total + sample, 0) / 1_000_000;
  return {
    sampleCount: samples.length,
    energyJoules: rounded(energyJoules),
    averageWatts: rounded(energyJoules / phaseDurationSeconds(phase)),
  };
}

function summarizeSystemPhase(meters, phase) {
  let sampleCount = 0;
  let energyMicroJoules = 0;
  let meterCount = 0;
  for (const readings of meters.values()) {
    const ordered = readings.toSorted((left, right) => left.timestampUnixMs - right.timestampUnixMs);
    if (ordered.length < 2) continue;
    const delta = ordered.at(-1).energyMicroJoules - ordered[0].energyMicroJoules;
    if (!Number.isFinite(delta) || delta < 0) continue;
    energyMicroJoules += delta;
    sampleCount += ordered.length;
    meterCount += 1;
  }
  if (meterCount === 0) return undefined;
  const energyJoules = energyMicroJoules / 1_000_000;
  return {
    sampleCount,
    energyJoules: rounded(energyJoules),
    averageWatts: rounded(energyJoules / phaseDurationSeconds(phase)),
  };
}

function normalizedCell(event, aliases) {
  for (const alias of aliases) {
    const value = event[alias];
    if (typeof value === 'string' && value.trim()) return value.trim();
  }
  return '';
}

function payloadValue(payload, aliases) {
  for (const alias of aliases) {
    const value = payload.get(alias);
    if (value) return value;
  }
  return undefined;
}

function finitePayloadNumber(payload, aliases) {
  const value = finiteNumber(payloadValue(payload, aliases));
  return value !== undefined && value >= 0 ? value : undefined;
}

function integerValue(payload, aliases) {
  const value = finitePayloadNumber(payload, aliases);
  return value !== undefined && Number.isInteger(value) ? value : undefined;
}

function finiteNumber(value) {
  if (typeof value !== 'string' || !value.trim()) return undefined;
  const parsed = Number(value.trim());
  return Number.isFinite(parsed) ? parsed : undefined;
}

function normalizeKey(value) {
  return String(value ?? '')
    .trim()
    .toLowerCase()
    .replaceAll(/[^a-z0-9]+/gu, '');
}

function normalizeProviderId(value) {
  return value.trim().toLowerCase().replaceAll(/[{}]/gu, '');
}

function phaseDurationSeconds(phase) {
  return (phase.endedUnixMs - phase.startedUnixMs) / 1_000;
}

function emptyPhase() {
  return { sampleCount: 0, energyJoules: null, averageWatts: null };
}

function rounded(value) {
  return Math.round(value * 1_000_000_000) / 1_000_000_000;
}
