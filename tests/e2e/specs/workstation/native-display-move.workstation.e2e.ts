import { execFile } from 'node:child_process';
import { promisify } from 'node:util';

const execFileAsync = promisify(execFile);

interface DisplayMoveResult {
  readonly monitorCount: number;
  readonly sourceDevice: string;
  readonly targetDevice: string;
  readonly sourceDpiX: number;
  readonly sourceDpiY: number;
  readonly targetDpiX: number;
  readonly targetDpiY: number;
  readonly originalX: number;
  readonly originalY: number;
  readonly originalWidth: number;
  readonly originalHeight: number;
  readonly movedX: number;
  readonly movedY: number;
  readonly movedWidth: number;
  readonly movedHeight: number;
  readonly targetReached: boolean;
}

interface RendererProbe {
  readonly actualOverlayWidth: number;
  readonly actualOverlayHeight: number;
  readonly frameIndex: number;
  readonly surfaceWidth: number;
  readonly surfaceHeight: number;
  readonly texturedAssets: number;
  readonly visibleItemCount: number;
}

function numericField(value: unknown, name: string): number {
  const field = Number(Reflect.get(value ?? {}, name));
  if (!Number.isFinite(field)) throw new TypeError(`Display-move field ${name} is unavailable`);
  return field;
}

async function readRendererProbe(): Promise<RendererProbe> {
  const probe = await browser.tauri.execute(async ({ core }) => ({
    surface: await core.invoke('viewport_e2e_surface_snapshot'),
    visibility: await core.invoke('viewport_visibility_snapshot'),
  }));
  const visibleItemIds = Reflect.get(probe.visibility ?? {}, 'visibleItemIds');
  return {
    actualOverlayWidth: numericField(probe.surface, 'actualOverlayWidth'),
    actualOverlayHeight: numericField(probe.surface, 'actualOverlayHeight'),
    frameIndex: numericField(probe.surface, 'frameIndex'),
    surfaceWidth: numericField(probe.surface, 'surfaceWidth'),
    surfaceHeight: numericField(probe.surface, 'surfaceHeight'),
    texturedAssets: numericField(probe.surface, 'texturedAssets'),
    visibleItemCount: Array.isArray(visibleItemIds) ? visibleItemIds.length : -1,
  };
}

async function hydrateSampleLibrary(): Promise<void> {
  await browser.tauri.execute(async ({ core }) => {
    const bridge = Reflect.get(window, 'infiniteViewerE2E');
    const hydrateLibrary = Reflect.get(bridge ?? {}, 'hydrateLibrary');
    if (typeof hydrateLibrary !== 'function') throw new TypeError('Missing hydrateLibrary bridge');
    const internals = Reflect.get(window, '__TAURI_INTERNALS__');
    const transformCallback = Reflect.get(internals ?? {}, 'transformCallback');
    if (typeof transformCallback !== 'function') throw new TypeError('Tauri callback API is unavailable');
    const callbackId = Number(Reflect.apply(transformCallback, internals, [() => undefined]));
    const folderGrantId = await core.invoke('library_open_sample_library');
    const result = await core.invoke('library_scan_folder', {
      folderGrantId,
      scanId: crypto.randomUUID(),
      onProgress: `__CHANNEL__:${callbackId}`,
    });
    const rootId = Reflect.get(result ?? {}, 'rootId');
    if (typeof rootId !== 'string') throw new TypeError('Sample scan did not return a root identifier');
    const page = await core.invoke('library_browse_page', { rootId, offset: 0, limit: 32 });
    const assets = Reflect.get(page ?? {}, 'assets');
    const total = Reflect.get(page ?? {}, 'total');
    if (!Array.isArray(assets) || typeof total !== 'number') throw new TypeError('Sample page is malformed');
    Reflect.apply(hydrateLibrary, bridge, [
      { rootId, rootPath: 'bundled-samples', total, offset: 0, assets },
    ]);
  });
  await browser.waitUntil(
    async () => {
      const probe = await readRendererProbe();
      return probe.texturedAssets === 3 && probe.visibleItemCount === 3;
    },
    { timeout: 30_000, interval: 250, timeoutMsg: 'Display-move fixture did not retain three textures' },
  );
}

const WINDOWS_DISPLAY_MOVE_SOURCE = String.raw`
using System;
using System.Collections.Generic;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Threading;

public sealed class InfiniteViewerDisplayMoveResult {
  public int monitorCount;
  public string sourceDevice;
  public string targetDevice;
  public uint sourceDpiX;
  public uint sourceDpiY;
  public uint targetDpiX;
  public uint targetDpiY;
  public int originalX;
  public int originalY;
  public int originalWidth;
  public int originalHeight;
  public int movedX;
  public int movedY;
  public int movedWidth;
  public int movedHeight;
  public bool targetReached;
}

public static class InfiniteViewerDisplayMove {
  private const uint MONITOR_DEFAULTTONEAREST = 2;
  private const int SW_RESTORE = 9;
  private delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lparam);
  private delegate bool MonitorEnumProc(IntPtr monitor, IntPtr hdc, IntPtr rect, IntPtr lparam);

  [StructLayout(LayoutKind.Sequential)]
  private struct RECT { public int Left; public int Top; public int Right; public int Bottom; }

  [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
  private struct MONITORINFOEX {
    public int Size;
    public RECT Monitor;
    public RECT Work;
    public uint Flags;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string DeviceName;
  }

  [DllImport("user32.dll")]
  private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lparam);

  [DllImport("user32.dll")]
  private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);

  [DllImport("user32.dll")]
  private static extern bool IsWindowVisible(IntPtr hwnd);

  [DllImport("user32.dll")]
  private static extern IntPtr GetWindow(IntPtr hwnd, uint command);

  [DllImport("user32.dll")]
  private static extern bool EnumDisplayMonitors(IntPtr hdc, IntPtr clip, MonitorEnumProc callback, IntPtr data);

  [DllImport("user32.dll")]
  private static extern IntPtr MonitorFromWindow(IntPtr hwnd, uint flags);

  [DllImport("user32.dll", CharSet = CharSet.Unicode)]
  private static extern bool GetMonitorInfo(IntPtr monitor, ref MONITORINFOEX info);

  [DllImport("user32.dll", SetLastError = true)]
  private static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);

  [DllImport("user32.dll", SetLastError = true)]
  private static extern bool MoveWindow(IntPtr hwnd, int x, int y, int width, int height, bool repaint);

  [DllImport("user32.dll")]
  private static extern bool ShowWindow(IntPtr hwnd, int command);

  [DllImport("user32.dll")]
  private static extern uint GetDpiForWindow(IntPtr hwnd);

  private static IntPtr FindMainWindow(uint processId) {
    IntPtr found = IntPtr.Zero;
    EnumWindows((hwnd, _) => {
      uint candidateProcessId;
      GetWindowThreadProcessId(hwnd, out candidateProcessId);
      if (candidateProcessId == processId && IsWindowVisible(hwnd) && GetWindow(hwnd, 4) == IntPtr.Zero) {
        found = hwnd;
        return false;
      }
      return true;
    }, IntPtr.Zero);
    if (found == IntPtr.Zero) throw new InvalidOperationException("Infinite Viewer top-level HWND was not found");
    return found;
  }

  private static List<IntPtr> Monitors() {
    List<IntPtr> monitors = new List<IntPtr>();
    if (!EnumDisplayMonitors(IntPtr.Zero, IntPtr.Zero, (monitor, _, __, ___) => {
      monitors.Add(monitor);
      return true;
    }, IntPtr.Zero)) throw new Win32Exception(Marshal.GetLastWin32Error());
    return monitors;
  }

  private static MONITORINFOEX MonitorInfo(IntPtr monitor) {
    MONITORINFOEX info = new MONITORINFOEX { Size = Marshal.SizeOf(typeof(MONITORINFOEX)) };
    if (!GetMonitorInfo(monitor, ref info)) throw new Win32Exception(Marshal.GetLastWin32Error());
    return info;
  }

  public static InfiniteViewerDisplayMoveResult Move(uint processId) {
    IntPtr hwnd = FindMainWindow(processId);
    ShowWindow(hwnd, SW_RESTORE);
    List<IntPtr> monitors = Monitors();
    if (monitors.Count < 2) throw new InvalidOperationException("Two active displays are required");
    IntPtr source = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
    IntPtr target = monitors.Find(monitor => monitor != source);
    if (target == IntPtr.Zero) throw new InvalidOperationException("A distinct target display is required");
    RECT original;
    if (!GetWindowRect(hwnd, out original)) throw new Win32Exception(Marshal.GetLastWin32Error());
    MONITORINFOEX sourceInfo = MonitorInfo(source);
    MONITORINFOEX targetInfo = MonitorInfo(target);
    uint sourceDpi = GetDpiForWindow(hwnd);
    int originalWidth = original.Right - original.Left;
    int originalHeight = original.Bottom - original.Top;
    int maximumWidth = Math.Max(targetInfo.Work.Right - targetInfo.Work.Left - 64, 640);
    int maximumHeight = Math.Max(targetInfo.Work.Bottom - targetInfo.Work.Top - 64, 480);
    int movedWidth = Math.Min(originalWidth + 32, maximumWidth);
    if (movedWidth == originalWidth) movedWidth = Math.Max(Math.Min(originalWidth - 32, maximumWidth), 640);
    int movedHeight = Math.Min(originalHeight, maximumHeight);
    int movedX = targetInfo.Work.Left + 32;
    int movedY = targetInfo.Work.Top + 32;
    if (!MoveWindow(hwnd, movedX, movedY, movedWidth, movedHeight, true)) {
      throw new Win32Exception(Marshal.GetLastWin32Error());
    }
    Thread.Sleep(250);
    uint targetDpi = GetDpiForWindow(hwnd);
    return new InfiniteViewerDisplayMoveResult {
      monitorCount = monitors.Count,
      sourceDevice = sourceInfo.DeviceName,
      targetDevice = targetInfo.DeviceName,
      sourceDpiX = sourceDpi,
      sourceDpiY = sourceDpi,
      targetDpiX = targetDpi,
      targetDpiY = targetDpi,
      originalX = original.Left,
      originalY = original.Top,
      originalWidth = originalWidth,
      originalHeight = originalHeight,
      movedX = movedX,
      movedY = movedY,
      movedWidth = movedWidth,
      movedHeight = movedHeight,
      targetReached = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) == target
    };
  }

  public static void Restore(uint processId, int x, int y, int width, int height) {
    IntPtr hwnd = FindMainWindow(processId);
    if (!MoveWindow(hwnd, x, y, width, height, true)) throw new Win32Exception(Marshal.GetLastWin32Error());
    Thread.Sleep(250);
  }
}
`;

async function runDisplayMoveScript(invocation: string): Promise<string> {
  const script = `Add-Type -TypeDefinition @'\n${WINDOWS_DISPLAY_MOVE_SOURCE}\n'@\n${invocation}`;
  const { stdout, stderr } = await execFileAsync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', script],
    { timeout: 15_000, windowsHide: true },
  );
  if (stderr.trim()) throw new Error(`Windows display move failed: ${stderr.trim()}`);
  return stdout.trim();
}

async function moveToOtherDisplay(processId: number): Promise<DisplayMoveResult> {
  const output = await runDisplayMoveScript(
    `$result = [InfiniteViewerDisplayMove]::Move(${processId}); $result | ConvertTo-Json -Compress`,
  );
  const result: unknown = JSON.parse(output);
  const monitorCount = numericField(result, 'monitorCount');
  const sourceDevice = Reflect.get(result ?? {}, 'sourceDevice');
  const targetDevice = Reflect.get(result ?? {}, 'targetDevice');
  if (typeof sourceDevice !== 'string' || typeof targetDevice !== 'string') {
    throw new TypeError('Display device identifiers are unavailable');
  }
  return {
    monitorCount,
    sourceDevice,
    targetDevice,
    sourceDpiX: numericField(result, 'sourceDpiX'),
    sourceDpiY: numericField(result, 'sourceDpiY'),
    targetDpiX: numericField(result, 'targetDpiX'),
    targetDpiY: numericField(result, 'targetDpiY'),
    originalX: numericField(result, 'originalX'),
    originalY: numericField(result, 'originalY'),
    originalWidth: numericField(result, 'originalWidth'),
    originalHeight: numericField(result, 'originalHeight'),
    movedX: numericField(result, 'movedX'),
    movedY: numericField(result, 'movedY'),
    movedWidth: numericField(result, 'movedWidth'),
    movedHeight: numericField(result, 'movedHeight'),
    targetReached: Reflect.get(result ?? {}, 'targetReached') === true,
  };
}

async function restoreWindow(processId: number, move: DisplayMoveResult): Promise<void> {
  await runDisplayMoveScript(
    `[InfiniteViewerDisplayMove]::Restore(${processId}, ${move.originalX}, ${move.originalY}, ${move.originalWidth}, ${move.originalHeight})`,
  );
}

describe('Infinite Viewer Windows physical display migration', () => {
  it('keeps the Vulkan overlay and three textures alive across two real monitors', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    await hydrateSampleLibrary();
    const processId = Number(
      await browser.tauri.execute(async ({ core }) => core.invoke('app_e2e_process_id')),
    );
    if (!Number.isInteger(processId) || processId <= 0) {
      throw new TypeError('Tauri application process identifier is invalid');
    }

    const before = await readRendererProbe();
    const move = await moveToOtherDisplay(processId);
    try {
      expect(move.monitorCount).toBeGreaterThanOrEqual(2);
      expect(move.sourceDevice).not.toBe(move.targetDevice);
      expect(move.targetReached).toBe(true);
      await browser.waitUntil(
        async () => {
          const [windowProbe, renderer] = await Promise.all([
            browser.execute(() => ({
              devicePixelRatio: window.devicePixelRatio,
              screenX: window.screenX,
              screenY: window.screenY,
            })),
            readRendererProbe(),
          ]);
          const targetScale = move.targetDpiX > 0 ? move.targetDpiX / 96 : windowProbe.devicePixelRatio;
          return (
            Math.abs(windowProbe.screenX - move.movedX) <= 32 &&
            Math.abs(windowProbe.screenY - move.movedY) <= 32 &&
            Math.abs(windowProbe.devicePixelRatio - targetScale) < 0.01 &&
            renderer.frameIndex > before.frameIndex &&
            renderer.surfaceWidth === renderer.actualOverlayWidth &&
            renderer.surfaceHeight === renderer.actualOverlayHeight &&
            renderer.texturedAssets === 3 &&
            renderer.visibleItemCount === 3
          );
        },
        {
          timeout: 15_000,
          interval: 100,
          timeoutMsg: 'The native viewport did not settle on the second physical display',
        },
      );
      const moved = await readRendererProbe();
      console.log(
        `DISPLAY_MOVE_EVIDENCE ${JSON.stringify({
          monitorCount: move.monitorCount,
          sourceDevice: move.sourceDevice,
          targetDevice: move.targetDevice,
          sourceDpi: [move.sourceDpiX, move.sourceDpiY],
          targetDpi: [move.targetDpiX, move.targetDpiY],
          mixedDpi: move.sourceDpiX !== move.targetDpiX || move.sourceDpiY !== move.targetDpiY,
          textures: moved.texturedAssets,
          visibleItems: moved.visibleItemCount,
        })}`,
      );
    } finally {
      await restoreWindow(processId, move);
    }

    await browser.waitUntil(
      async () => {
        const renderer = await readRendererProbe();
        return (
          renderer.frameIndex > before.frameIndex &&
          renderer.surfaceWidth === renderer.actualOverlayWidth &&
          renderer.surfaceHeight === renderer.actualOverlayHeight &&
          renderer.texturedAssets === 3 &&
          renderer.visibleItemCount === 3
        );
      },
      {
        timeout: 15_000,
        interval: 100,
        timeoutMsg: 'The native viewport did not settle after returning to the original display',
      },
    );
  });
});
