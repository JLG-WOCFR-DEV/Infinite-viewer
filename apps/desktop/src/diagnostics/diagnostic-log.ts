export const DIAGNOSTIC_LOG_LIMIT = 200;
export const DIAGNOSTIC_MESSAGE_LIMIT = 2_000;

export type DiagnosticLevel = 'error' | 'warn' | 'info';

export interface DiagnosticEntry {
  readonly id: number;
  readonly atMs: number;
  readonly level: DiagnosticLevel;
  readonly source: string;
  readonly message: string;
}

export function truncateDiagnosticText(value: string, limit = DIAGNOSTIC_MESSAGE_LIMIT): string {
  if (value.length <= limit) return value;
  return `${value.slice(0, limit)}… [${value.length - limit} car. omis]`;
}

export function formatDiagnosticValue(value: unknown): string {
  if (typeof value === 'string') return truncateDiagnosticText(value);
  if (value instanceof Error) {
    const stack = value.stack?.split('\n').slice(0, 4).join('\n');
    const headline = `${value.name}: ${value.message}`;
    return truncateDiagnosticText(stack && stack !== value.message ? `${headline}\n${stack}` : headline);
  }
  if (value === undefined) return 'undefined';
  if (value === null) return 'null';
  try {
    return truncateDiagnosticText(JSON.stringify(value));
  } catch {
    return truncateDiagnosticText(Object.prototype.toString.call(value));
  }
}

export function formatDiagnosticArguments(args: ReadonlyArray<unknown>): string {
  if (args.length === 0) return '(sans message)';
  return args.map((arg) => formatDiagnosticValue(arg)).join(' ');
}

export function appendDiagnosticEntry(
  entries: ReadonlyArray<DiagnosticEntry>,
  entry: Omit<DiagnosticEntry, 'id'> & { readonly id?: number },
  nextId: number,
): { readonly entries: ReadonlyArray<DiagnosticEntry>; readonly nextId: number } {
  const recorded: DiagnosticEntry = {
    id: entry.id ?? nextId,
    atMs: entry.atMs,
    level: entry.level,
    source: entry.source,
    message: truncateDiagnosticText(entry.message),
  };
  const nextEntries = [...entries, recorded];
  return {
    entries:
      nextEntries.length > DIAGNOSTIC_LOG_LIMIT ? nextEntries.slice(-DIAGNOSTIC_LOG_LIMIT) : nextEntries,
    nextId: recorded.id + 1,
  };
}

export function countDiagnosticLevels(entries: ReadonlyArray<DiagnosticEntry>): {
  readonly errors: number;
  readonly warnings: number;
} {
  return entries.reduce(
    (counts, entry) => {
      if (entry.level === 'error') return { ...counts, errors: counts.errors + 1 };
      if (entry.level === 'warn') return { ...counts, warnings: counts.warnings + 1 };
      return counts;
    },
    { errors: 0, warnings: 0 },
  );
}

export function formatDiagnosticTimestamp(atMs: number): string {
  const date = new Date(atMs);
  const hours = String(date.getHours()).padStart(2, '0');
  const minutes = String(date.getMinutes()).padStart(2, '0');
  const seconds = String(date.getSeconds()).padStart(2, '0');
  const millis = String(date.getMilliseconds()).padStart(3, '0');
  return `${hours}:${minutes}:${seconds}.${millis}`;
}

export function formatDiagnosticLine(entry: DiagnosticEntry): string {
  return `${formatDiagnosticTimestamp(entry.atMs)}  ${entry.level.toUpperCase().padEnd(5)}  ${entry.source}  ${entry.message}`;
}
