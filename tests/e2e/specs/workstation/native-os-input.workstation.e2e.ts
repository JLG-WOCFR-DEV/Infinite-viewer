import { execFile } from 'node:child_process';
import { setTimeout as delay } from 'node:timers/promises';
import { promisify } from 'node:util';

const execFileAsync = promisify(execFile);

interface SurfaceSnapshot {
  readonly overlayX: number;
  readonly overlayY: number;
  readonly overlayWidth: number;
  readonly overlayHeight: number;
  readonly texturedAssets: number;
}

function numericField(value: unknown, name: string): number {
  const field = Number(Reflect.get(value ?? {}, name));
  if (!Number.isFinite(field)) throw new TypeError(`Native OS input field ${name} is unavailable`);
  return field;
}

async function readFrameIndex(): Promise<number> {
  const snapshot = await browser.tauri.execute(async ({ core }) =>
    core.invoke('viewport_benchmark_snapshot'),
  );
  return numericField(snapshot, 'frameIndex');
}

async function readSurfaceSnapshot(): Promise<SurfaceSnapshot> {
  const snapshot = await browser.tauri.execute(async ({ core }) =>
    core.invoke('viewport_e2e_surface_snapshot'),
  );
  return {
    overlayX: numericField(snapshot, 'overlayX'),
    overlayY: numericField(snapshot, 'overlayY'),
    overlayWidth: numericField(snapshot, 'overlayWidth'),
    overlayHeight: numericField(snapshot, 'overlayHeight'),
    texturedAssets: numericField(snapshot, 'texturedAssets'),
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
  await browser.waitUntil(async () => (await readSurfaceSnapshot()).texturedAssets === 3, {
    timeout: 30_000,
    interval: 250,
    timeoutMsg: 'Native OS input fixture did not retain three textures',
  });
}

async function waitForStableFrame(): Promise<number> {
  let frameIndex = await readFrameIndex();
  for (let stableChecks = 0; stableChecks < 3;) {
    // oxlint-disable-next-line eslint/no-await-in-loop -- Stability requires ordered wall-clock samples.
    await delay(100);
    // oxlint-disable-next-line eslint/no-await-in-loop -- Native frame snapshots must be compared sequentially.
    const nextFrameIndex = await readFrameIndex();
    if (nextFrameIndex === frameIndex) {
      stableChecks += 1;
    } else {
      stableChecks = 0;
      frameIndex = nextFrameIndex;
    }
  }
  return frameIndex;
}

async function expectFrameAfterOsInput(previousFrameIndex: number, label: string): Promise<void> {
  await browser.waitUntil(async () => (await readFrameIndex()) > previousFrameIndex, {
    timeout: 2_000,
    interval: 20,
    timeoutMsg: `${label} did not advance the native frame beyond ${previousFrameIndex}`,
  });
}

const WINDOWS_SEND_INPUT_SOURCE = String.raw`
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
using System.Threading;

public static class AtlasWindowsSendInput {
  private const uint INPUT_MOUSE = 0;
  private const uint INPUT_KEYBOARD = 1;
  private const uint MOUSEEVENTF_LEFTDOWN = 0x0002;
  private const uint MOUSEEVENTF_LEFTUP = 0x0004;
  private const uint MOUSEEVENTF_WHEEL = 0x0800;
  private const uint KEYEVENTF_KEYUP = 0x0002;
  private const ushort VK_CONTROL = 0x11;
  private const uint GA_ROOT = 2;

  private delegate bool EnumWindowsProc(IntPtr hwnd, IntPtr lparam);

  [StructLayout(LayoutKind.Sequential)]
  private struct POINT { public int X; public int Y; }

  [StructLayout(LayoutKind.Sequential)]
  private struct MOUSEINPUT {
    public int Dx;
    public int Dy;
    public uint MouseData;
    public uint Flags;
    public uint Time;
    public UIntPtr ExtraInfo;
  }

  [StructLayout(LayoutKind.Sequential)]
  private struct KEYBDINPUT {
    public ushort VirtualKey;
    public ushort Scan;
    public uint Flags;
    public uint Time;
    public UIntPtr ExtraInfo;
  }

  [StructLayout(LayoutKind.Explicit)]
  private struct INPUTUNION {
    [FieldOffset(0)] public MOUSEINPUT Mouse;
    [FieldOffset(0)] public KEYBDINPUT Keyboard;
  }

  [StructLayout(LayoutKind.Sequential)]
  private struct INPUT { public uint Type; public INPUTUNION Union; }

  [DllImport("user32.dll")]
  private static extern bool EnumWindows(EnumWindowsProc callback, IntPtr lparam);

  [DllImport("user32.dll")]
  private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint processId);

  [DllImport("user32.dll")]
  private static extern bool IsWindowVisible(IntPtr hwnd);

  [DllImport("user32.dll")]
  private static extern IntPtr GetWindow(IntPtr hwnd, uint command);

  [DllImport("user32.dll")]
  private static extern bool ClientToScreen(IntPtr hwnd, ref POINT point);

  [DllImport("user32.dll")]
  private static extern bool SetForegroundWindow(IntPtr hwnd);

  [DllImport("user32.dll")]
  private static extern IntPtr GetForegroundWindow();

  [DllImport("user32.dll")]
  private static extern bool AttachThreadInput(uint attachThread, uint attachToThread, bool attach);

  [DllImport("user32.dll")]
  private static extern bool BringWindowToTop(IntPtr hwnd);

  [DllImport("user32.dll")]
  private static extern IntPtr SetFocus(IntPtr hwnd);

  [DllImport("user32.dll")]
  private static extern bool ShowWindow(IntPtr hwnd, int command);

  [DllImport("kernel32.dll")]
  private static extern uint GetCurrentThreadId();

  [DllImport("user32.dll")]
  private static extern IntPtr GetAncestor(IntPtr hwnd, uint flags);

  [DllImport("user32.dll")]
  private static extern bool SetCursorPos(int x, int y);

  [DllImport("user32.dll", SetLastError = true)]
  private static extern uint SendInput(uint inputCount, INPUT[] inputs, int inputSize);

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

  private static POINT ClientOrigin(IntPtr hwnd) {
    POINT origin = new POINT();
    if (!ClientToScreen(hwnd, ref origin)) throw new Win32Exception(Marshal.GetLastWin32Error());
    return origin;
  }

  private static void Focus(IntPtr hwnd) {
    IntPtr foreground = GetForegroundWindow();
    uint ignoredProcessId;
    uint foregroundThread = GetWindowThreadProcessId(foreground, out ignoredProcessId);
    uint currentThread = GetCurrentThreadId();
    bool attached = foregroundThread != 0 && foregroundThread != currentThread
      && AttachThreadInput(currentThread, foregroundThread, true);
    try {
      ShowWindow(hwnd, 9);
      BringWindowToTop(hwnd);
      SetForegroundWindow(hwnd);
      SetFocus(hwnd);
    } finally {
      if (attached) AttachThreadInput(currentThread, foregroundThread, false);
    }
    Thread.Sleep(80);
    IntPtr foregroundRoot = GetAncestor(GetForegroundWindow(), GA_ROOT);
    if (foregroundRoot != hwnd) throw new InvalidOperationException("Infinite Viewer did not become foreground");
  }

  private static void Mouse(uint flags, int data) {
    INPUT input = new INPUT {
      Type = INPUT_MOUSE,
      Union = new INPUTUNION {
        Mouse = new MOUSEINPUT { MouseData = unchecked((uint)data), Flags = flags }
      }
    };
    if (SendInput(1, new[] { input }, Marshal.SizeOf(typeof(INPUT))) != 1) {
      throw new Win32Exception(Marshal.GetLastWin32Error());
    }
  }

  private static void Key(ushort virtualKey, bool released) {
    INPUT input = new INPUT {
      Type = INPUT_KEYBOARD,
      Union = new INPUTUNION {
        Keyboard = new KEYBDINPUT { VirtualKey = virtualKey, Flags = released ? KEYEVENTF_KEYUP : 0 }
      }
    };
    if (SendInput(1, new[] { input }, Marshal.SizeOf(typeof(INPUT))) != 1) {
      throw new Win32Exception(Marshal.GetLastWin32Error());
    }
  }

  private static POINT ScreenPoint(uint processId, int clientX, int clientY) {
    IntPtr hwnd = FindMainWindow(processId);
    Focus(hwnd);
    POINT origin = ClientOrigin(hwnd);
    POINT point = new POINT { X = origin.X + clientX, Y = origin.Y + clientY };
    if (!SetCursorPos(point.X, point.Y)) throw new Win32Exception(Marshal.GetLastWin32Error());
    Thread.Sleep(40);
    return point;
  }

  public static void Wheel(uint processId, int clientX, int clientY, int delta, bool control) {
    ScreenPoint(processId, clientX, clientY);
    if (control) Key(VK_CONTROL, false);
    try {
      Mouse(MOUSEEVENTF_WHEEL, delta);
    } finally {
      if (control) Key(VK_CONTROL, true);
    }
  }

  public static void Drag(uint processId, int startClientX, int startClientY, int endClientX, int endClientY) {
    POINT start = ScreenPoint(processId, startClientX, startClientY);
    IntPtr hwnd = FindMainWindow(processId);
    POINT origin = ClientOrigin(hwnd);
    Mouse(MOUSEEVENTF_LEFTDOWN, 0);
    try {
      for (int step = 1; step <= 8; step++) {
        int x = start.X + ((origin.X + endClientX - start.X) * step / 8);
        int y = start.Y + ((origin.Y + endClientY - start.Y) * step / 8);
        if (!SetCursorPos(x, y)) throw new Win32Exception(Marshal.GetLastWin32Error());
        Thread.Sleep(8);
      }
    } finally {
      Mouse(MOUSEEVENTF_LEFTUP, 0);
    }
  }
}
`;

async function runWindowsSendInput(invocation: string): Promise<void> {
  const script = `Add-Type -TypeDefinition @'\n${WINDOWS_SEND_INPUT_SOURCE}\n'@\n${invocation}`;
  const { stderr } = await execFileAsync(
    'powershell.exe',
    ['-NoProfile', '-NonInteractive', '-Command', script],
    { timeout: 10_000, windowsHide: true },
  );
  if (stderr.trim()) throw new Error(`Windows SendInput failed: ${stderr.trim()}`);
}

describe('Infinite Viewer Windows native OS input', () => {
  it('routes real wheel, Ctrl-wheel, and pointer drag through the viewport overlay', async () => {
    await $('[data-testid="atlas-app"]').waitForDisplayed({ timeout: 15_000 });
    await hydrateSampleLibrary();
    const surface = await readSurfaceSnapshot();
    const processId = Number(
      await browser.tauri.execute(async ({ core }) => core.invoke('app_e2e_process_id')),
    );
    if (!Number.isInteger(processId) || processId <= 0) {
      throw new TypeError('Tauri application process identifier is invalid');
    }
    const centerX = Math.round(surface.overlayX + surface.overlayWidth / 2);
    const centerY = Math.round(surface.overlayY + surface.overlayHeight / 2);

    let frameIndex = await waitForStableFrame();
    await runWindowsSendInput(
      `[AtlasWindowsSendInput]::Wheel(${processId}, ${centerX}, ${centerY}, -120, $false)`,
    );
    await expectFrameAfterOsInput(frameIndex, 'Windows wheel zoom');

    frameIndex = await waitForStableFrame();
    await runWindowsSendInput(
      `[AtlasWindowsSendInput]::Wheel(${processId}, ${centerX}, ${centerY}, -120, $true)`,
    );
    await expectFrameAfterOsInput(frameIndex, 'Windows Ctrl-wheel zoom');

    frameIndex = await waitForStableFrame();
    await runWindowsSendInput(
      `[AtlasWindowsSendInput]::Drag(${processId}, ${centerX - 80}, ${centerY}, ${centerX + 80}, ${centerY + 40})`,
    );
    await expectFrameAfterOsInput(frameIndex, 'Windows pointer drag');
  });
});
