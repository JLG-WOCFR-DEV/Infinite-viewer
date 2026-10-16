export function macosE2eBundlePath(repositoryRoot: string): string;
export function macosE2eProcessIds(processTable: string, repositoryRoot: string): number[];
export function stopMacosE2eAppProcesses(repositoryRoot: string): Promise<number[]>;
export function prepareMacosE2eApp(repositoryRoot: string, desktopBinaryPath: string): Promise<string | null>;
