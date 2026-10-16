import type { LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { ViewerTooltipProvider } from '@infinite-viewer/ui';
import {
  viewerLightTheme,
  viewerShadcnDarkTheme,
  viewerShadcnLightTheme,
  viewerTokens,
} from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { isTauri } from '@tauri-apps/api/core';
import { useEffect, type CSSProperties, type ReactNode } from 'react';

import type { PhotoBackground } from '../photo-background-model';
import {
  FONT_FAMILY_STACKS,
  type FontFamilyPreset,
  type InterfaceMode,
  type ThemeStyle,
  type FocusInspect,
  type FocusSession,
} from '../stores/use-ui-store';

const WEBVIEW_READY_MS = performance.now();

interface ApplicationFrameProps {
  readonly layoutMode: LayoutMode;
  readonly interfaceMode: InterfaceMode;
  readonly theme: ThemeMode;
  readonly themeStyle: ThemeStyle;
  readonly fontFamily: FontFamilyPreset;
  readonly fontScale: number;
  readonly toolbarVisible: boolean;
  readonly statusBarVisible: boolean;
  readonly diagnosticConsoleOpen: boolean;
  readonly focusSession: FocusSession;
  readonly focusInspect: FocusInspect;
  readonly inspectImmersive: boolean;
  readonly photoBackground: PhotoBackground;
  readonly children: ReactNode;
}

interface TypographyStyle extends CSSProperties {
  readonly '--infinite-viewer-font-sans': string;
  readonly '--infinite-viewer-font-scale': string;
}

const styles = stylex.create({
  root: {
    width: '100%',
    height: '100%',
    display: 'grid',
    gridTemplateRows: `${viewerTokens.toolbarHeight} minmax(0, 1fr) auto ${viewerTokens.statusHeight}`,
    backgroundColor: viewerTokens.chrome,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
  },
  rootWithJournal: {
    gridTemplateRows: `${viewerTokens.toolbarHeight} minmax(0, 1fr) 220px auto ${viewerTokens.statusHeight}`,
  },
  spatialRoot: {
    gridTemplateRows: `${viewerTokens.spatialToolbarHeight} minmax(0, 1fr) auto ${viewerTokens.spatialStatusHeight}`,
    backgroundColor: viewerTokens.chrome,
  },
  nativeSurface: {
    // Metal is composed below the WebView on macOS; only the chrome may paint an opaque background.
    backgroundColor: 'transparent',
  },
  spatialRootWithJournal: {
    gridTemplateRows: `${viewerTokens.spatialToolbarHeight} minmax(0, 1fr) 220px auto ${viewerTokens.spatialStatusHeight}`,
  },
  noToolbar: {
    gridTemplateRows: `0 minmax(0, 1fr) auto ${viewerTokens.statusHeight}`,
  },
  noStatus: {
    gridTemplateRows: `${viewerTokens.toolbarHeight} minmax(0, 1fr) auto 0`,
  },
  noChrome: {
    gridTemplateRows: '0 minmax(0, 1fr) auto 0',
  },
  noToolbarWithJournal: {
    gridTemplateRows: `0 minmax(0, 1fr) 220px auto ${viewerTokens.statusHeight}`,
  },
  noStatusWithJournal: {
    gridTemplateRows: `${viewerTokens.toolbarHeight} minmax(0, 1fr) 220px auto 0`,
  },
  noChromeWithJournal: {
    gridTemplateRows: '0 minmax(0, 1fr) 220px auto 0',
  },
  spatialNoToolbar: {
    gridTemplateRows: `0 minmax(0, 1fr) auto ${viewerTokens.spatialStatusHeight}`,
  },
  spatialNoStatus: {
    gridTemplateRows: `${viewerTokens.spatialToolbarHeight} minmax(0, 1fr) auto 0`,
  },
  spatialNoToolbarWithJournal: {
    gridTemplateRows: `0 minmax(0, 1fr) 220px auto ${viewerTokens.spatialStatusHeight}`,
  },
  spatialNoStatusWithJournal: {
    gridTemplateRows: `${viewerTokens.spatialToolbarHeight} minmax(0, 1fr) 220px auto 0`,
  },
});

export function ApplicationFrame({
  layoutMode,
  interfaceMode,
  theme,
  themeStyle,
  fontFamily,
  fontScale,
  toolbarVisible,
  statusBarVisible,
  diagnosticConsoleOpen,
  focusSession,
  focusInspect,
  inspectImmersive,
  photoBackground,
  children,
}: ApplicationFrameProps) {
  useEffect(() => {
    document.documentElement.dataset['theme'] = theme;
  }, [theme]);

  useEffect(() => {
    const root = document.documentElement;
    root.dataset['fontFamily'] = fontFamily;
    root.dataset['fontScale'] = String(fontScale);
    root.style.setProperty('--infinite-viewer-font-sans', FONT_FAMILY_STACKS[fontFamily]);
    root.style.setProperty('--infinite-viewer-font-scale', String(fontScale));
  }, [fontFamily, fontScale]);

  const spatial = interfaceMode === 'spatial';
  const noChrome = !toolbarVisible && !statusBarVisible;
  const typographyStyle: TypographyStyle = {
    '--infinite-viewer-font-sans': FONT_FAMILY_STACKS[fontFamily],
    '--infinite-viewer-font-scale': String(fontScale),
  };

  return (
    <ViewerTooltipProvider>
      <div
        data-testid="atlas-app"
        data-layout-mode={layoutMode}
        data-interface-mode={interfaceMode}
        data-theme={theme}
        data-theme-style={themeStyle}
        data-font-family={fontFamily}
        data-font-scale={fontScale}
        data-toolbar-visible={toolbarVisible ? 'true' : 'false'}
        data-status-visible={statusBarVisible ? 'true' : 'false'}
        data-focus-session={focusSession}
        data-focus-inspect={focusInspect}
        data-inspect-immersive={inspectImmersive ? 'true' : 'false'}
        data-photo-background={photoBackground}
        data-webview-ready-ms={WEBVIEW_READY_MS}
        {...stylex.props(
          styles.root,
          !spatial && diagnosticConsoleOpen && styles.rootWithJournal,
          spatial && styles.spatialRoot,
          spatial && diagnosticConsoleOpen && styles.spatialRootWithJournal,
          !spatial && !diagnosticConsoleOpen && !toolbarVisible && statusBarVisible && styles.noToolbar,
          !spatial && !diagnosticConsoleOpen && toolbarVisible && !statusBarVisible && styles.noStatus,
          !diagnosticConsoleOpen && noChrome && styles.noChrome,
          !spatial &&
            diagnosticConsoleOpen &&
            !toolbarVisible &&
            statusBarVisible &&
            styles.noToolbarWithJournal,
          !spatial &&
            diagnosticConsoleOpen &&
            toolbarVisible &&
            !statusBarVisible &&
            styles.noStatusWithJournal,
          diagnosticConsoleOpen && noChrome && styles.noChromeWithJournal,
          spatial && !diagnosticConsoleOpen && !toolbarVisible && statusBarVisible && styles.spatialNoToolbar,
          spatial && !diagnosticConsoleOpen && toolbarVisible && !statusBarVisible && styles.spatialNoStatus,
          spatial &&
            diagnosticConsoleOpen &&
            !toolbarVisible &&
            statusBarVisible &&
            styles.spatialNoToolbarWithJournal,
          spatial &&
            diagnosticConsoleOpen &&
            toolbarVisible &&
            !statusBarVisible &&
            styles.spatialNoStatusWithJournal,
          themeStyle === 'macos' && theme === 'light' && viewerLightTheme,
          themeStyle === 'shadcn' && theme === 'dark' && viewerShadcnDarkTheme,
          themeStyle === 'shadcn' && theme === 'light' && viewerShadcnLightTheme,
          isTauri() && navigator.platform.startsWith('Mac') && styles.nativeSurface,
        )}
        style={typographyStyle}
      >
        {children}
      </div>
    </ViewerTooltipProvider>
  );
}
