export function browserE2EPort(value?: string): number;
export function browserDriverPort(value?: string): number;
export function chromeDriverPortFromOutput(output: string): number | null;
export function browserTestCount(junitReport: string): number;
export function pruneIncompleteChromedriverCache(cacheRoot: string): Promise<void>;
