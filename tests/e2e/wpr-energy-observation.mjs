const ENERGY_ESTIMATION_PROVIDER = 'microsoft-windows-energy-estimation-engine';
const POWER_METER_PROVIDER = 'microsoft-windows-power-meter-polling';
const FILETIME_TICKS_PER_MILLISECOND = 10_000n;
const HUNDRED_NANOSECONDS_TO_SECONDS = 1e-7;
const PICOWATT_HOUR_TO_JOULES = 3.6e-9;
const MAXIMUM_SAFE_INTEGER = BigInt(Number.MAX_SAFE_INTEGER);

export function summarizeWprEnergy({
  csvDocuments,
  processSnapshot,
  traceStartedUnixMs,
  phases,
}) {
  validateInputs(csvDocuments, processSnapshot, traceStartedUnixMs, phases);
  const events = csvDocuments.flatMap(parseTracerptCsvDocument);
  const traceOrigin = minimumClockTime(events);
  const targetNames = new Set(
    processSnapshot.processes.map(({ name }) => normalizeExecutableName(name)).filter(Boolean),
  );
  const providerEventCounts = { energyEstimationEngine: 0, powerMeterPolling: 0 };
  const meterNames = new Map();
  const meterReadings = [];
  let processCandidateEventCount = 0;

  for (const event of events) {
    const provider = identifyProvider(event.eventname);
    if (!provider) continue;
    providerEventCounts[provider] += 1;

    if (provider === 'energyEstimationEngine' && event.eventid === '37') {
      const appName = normalizeExecutableName(event.userData[0]);
      if (appName && targetNames.has(appName)) processCandidateEventCount += 1;
    }

    if (provider === 'powerMeterPolling' && event.eventid === '2') {
      const meterId = event.userData[0]?.trim().toLowerCase();
      const channelName = event.userData[3]?.trim();
      if (meterId && channelName) meterNames.set(meterId, channelName);
    }

    if (provider === 'powerMeterPolling' && event.eventid === '4') {
      const meterId = event.userData[0]?.trim().toLowerCase();
      const absoluteEnergy = unsignedInteger(event.userData[1]);
      const absoluteTime = unsignedInteger(event.userData[2]);
      const clockTime = unsignedInteger(event.clocktime);
      if (
        meterId &&
        absoluteEnergy !== undefined &&
        absoluteTime !== undefined &&
        clockTime !== undefined
      ) {
        meterReadings.push({ meterId, absoluteEnergy, absoluteTime, clockTime });
      }
    }
  }

  const systemReadings = { idle: new Map(), active: new Map() };
  for (const reading of meterReadings) {
    const channelName = meterNames.get(reading.meterId);
    if (!channelName || !/(?:^|_)pkg$/iu.test(channelName)) continue;
    const timestampUnixMs =
      traceStartedUnixMs + Number((reading.clockTime - traceOrigin) / FILETIME_TICKS_PER_MILLISECOND);
    const phase = phaseAt(timestampUnixMs, phases);
    if (!phase) continue;
    const readings = systemReadings[phase].get(reading.meterId) ?? [];
    readings.push(reading);
    systemReadings[phase].set(reading.meterId, readings);
  }

  const systemIdle = summarizeSystemPhase(systemReadings.idle);
  const systemActive = summarizeSystemPhase(systemReadings.active);
  const systemMeasurementAvailable = systemIdle !== undefined && systemActive !== undefined;

  return {
    providerEventCounts,
    process: {
      attributionAvailable: false,
      attributionBasis: 'app-name-only',
      candidateEventCount: processCandidateEventCount,
      sameNameIsolation: processSnapshot.sameNameIsolation,
      idle: emptyPhase(),
      active: emptyPhase(),
      activeMinusIdleWatts: null,
    },
    system: {
      measurementAvailable: systemMeasurementAvailable,
      unit: 'picowatt-hours',
      idle: systemIdle ?? emptyPhase(),
      active: systemActive ?? emptyPhase(),
      activeMinusIdleWatts: systemMeasurementAvailable
        ? rounded(systemActive.averageWatts - systemIdle.averageWatts)
        : null,
    },
    energyGateClosed: false,
  };
}

function validateInputs(csvDocuments, processSnapshot, traceStartedUnixMs, phases) {
  if (!Array.isArray(csvDocuments) || csvDocuments.some((document) => typeof document !== 'string')) {
    throw new TypeError('WPR energy input must contain tracerpt CSV documents.');
  }
  if (
    !processSnapshot ||
    typeof processSnapshot.sameNameIsolation !== 'boolean' ||
    !Array.isArray(processSnapshot.processes) ||
    processSnapshot.processes.some(
      (process) =>
        !Number.isInteger(process?.processId) ||
        process.processId <= 0 ||
        typeof process.name !== 'string' ||
        !process.name.trim(),
    )
  ) {
    throw new TypeError('WPR process snapshot must contain named positive process identifiers.');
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

function parseTracerptCsvDocument(source) {
  const rows = parseCsvRows(source.replace(/^\uFEFF/u, ''));
  const headers = rows.shift()?.map(normalizeKey) ?? [];
  const userDataIndex = headers.indexOf('userdata');
  for (const requiredHeader of ['eventname', 'eventid', 'clocktime']) {
    if (!headers.includes(requiredHeader))
      throw new TypeError(`tracerpt CSV is missing the ${requiredHeader} column.`);
  }
  if (userDataIndex < 0) throw new TypeError('tracerpt CSV is missing the user data column.');

  return rows
    .filter((row) => row.some((cell) => cell.trim()))
    .map((row) => {
      const event = Object.fromEntries(
        headers.slice(0, userDataIndex).map((header, index) => [header, row[index]?.trim() ?? '']),
      );
      event.userData = row.slice(userDataIndex).map((cell) => cell.trim());
      return event;
    });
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

function minimumClockTime(events) {
  let minimum;
  for (const event of events) {
    const clockTime = unsignedInteger(event.clocktime);
    if (clockTime !== undefined && (minimum === undefined || clockTime < minimum)) minimum = clockTime;
  }
  if (minimum === undefined) throw new TypeError('tracerpt CSV has no valid clock time.');
  return minimum;
}

function identifyProvider(providerName) {
  const name = providerName.trim().toLowerCase();
  if (name === ENERGY_ESTIMATION_PROVIDER) return 'energyEstimationEngine';
  if (name === POWER_METER_PROVIDER) return 'powerMeterPolling';
  return undefined;
}

function phaseAt(timestampUnixMs, phases) {
  for (const phaseName of ['idle', 'active']) {
    const phase = phases[phaseName];
    if (timestampUnixMs >= phase.startedUnixMs && timestampUnixMs <= phase.endedUnixMs) return phaseName;
  }
  return undefined;
}

function summarizeSystemPhase(meters) {
  let sampleCount = 0;
  let meterCount = 0;
  let energyJoules = 0;
  let averageWatts = 0;
  let measuredDurationMs = Infinity;
  for (const readings of meters.values()) {
    const ordered = readings.toSorted((left, right) =>
      left.absoluteTime < right.absoluteTime ? -1 : left.absoluteTime > right.absoluteTime ? 1 : 0,
    );
    if (ordered.length < 2) continue;
    const energyDelta = ordered.at(-1).absoluteEnergy - ordered[0].absoluteEnergy;
    const timeDelta = ordered.at(-1).absoluteTime - ordered[0].absoluteTime;
    if (energyDelta < 0n || timeDelta <= 0n) continue;
    const energyDeltaNumber = safeIntegerNumber(energyDelta);
    const timeDeltaNumber = safeIntegerNumber(timeDelta);
    if (energyDeltaNumber === undefined || timeDeltaNumber === undefined) continue;
    const meterEnergyJoules = energyDeltaNumber * PICOWATT_HOUR_TO_JOULES;
    const meterDurationSeconds = timeDeltaNumber * HUNDRED_NANOSECONDS_TO_SECONDS;
    energyJoules += meterEnergyJoules;
    averageWatts += meterEnergyJoules / meterDurationSeconds;
    measuredDurationMs = Math.min(measuredDurationMs, meterDurationSeconds * 1_000);
    sampleCount += ordered.length;
    meterCount += 1;
  }
  if (meterCount === 0) return undefined;
  return {
    sampleCount,
    meterCount,
    measuredDurationMs: rounded(measuredDurationMs),
    energyJoules: rounded(energyJoules),
    averageWatts: rounded(averageWatts),
  };
}

function normalizeExecutableName(value) {
  const withoutTags = String(value ?? '').trim().replace(/\s+\[.*$/u, '');
  return withoutTags.split(/[\\/]/u).at(-1)?.trim().toLowerCase() ?? '';
}

function unsignedInteger(value) {
  const normalized = String(value ?? '').trim();
  if (!/^(?:0x[0-9a-f]+|[0-9]+)$/iu.test(normalized)) return undefined;
  try {
    return BigInt(normalized);
  } catch {
    return undefined;
  }
}

function safeIntegerNumber(value) {
  if (value < 0n || value > MAXIMUM_SAFE_INTEGER) return undefined;
  return Number.parseInt(value.toString(), 10);
}

function normalizeKey(value) {
  return String(value ?? '')
    .trim()
    .toLowerCase()
    .replaceAll(/[^a-z0-9]+/gu, '');
}

function emptyPhase() {
  return {
    sampleCount: 0,
    meterCount: 0,
    measuredDurationMs: null,
    energyJoules: null,
    averageWatts: null,
  };
}

function rounded(value) {
  return Math.round(value * 1_000_000_000) / 1_000_000_000;
}
