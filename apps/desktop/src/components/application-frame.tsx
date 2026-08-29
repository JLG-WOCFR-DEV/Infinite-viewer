import type { LayoutMode, ThemeMode } from '@infinite-viewer/contracts';
import { ViewerTooltipProvider } from '@infinite-viewer/ui';
import { viewerLightTheme, viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { useEffect, type ReactNode } from 'react';

import type { InterfaceMode } from '../stores/use-ui-store';

const WEBVIEW_READY_MS = performance.now();

interface ApplicationFrameProps {
  readonly layoutMode: LayoutMode;
  readonly interfaceMode: InterfaceMode;
  readonly theme: ThemeMode;
  readonly diagnosticConsoleOpen: boolean;
  readonly children: ReactNode;
}

const styles = stylex.create({
  root: {
    width: '100%',
    height: '100%',
    display: 'grid',
    gridTemplateRows: `${viewerTokens.toolbarHeight} minmax(0, 1fr) ${viewerTokens.statusHeight}`,
    backgroundColor: viewerTokens.canvas,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontSans,
  },
  rootWithJournal: {
    gridTemplateRows: `${viewerTokens.toolbarHeight} minmax(0, 1fr) 220px ${viewerTokens.statusHeight}`,
  },
  spatialRoot: {
    gridTemplateRows: `${viewerTokens.spatialToolbarHeight} minmax(0, 1fr) ${viewerTokens.spatialStatusHeight}`,
    backgroundColor: viewerTokens.chrome,
  },
  spatialRootWithJournal: {
    gridTemplateRows: `${viewerTokens.spatialToolbarHeight} minmax(0, 1fr) 220px ${viewerTokens.spatialStatusHeight}`,
  },
});

export function ApplicationFrame({
  layoutMode,
  interfaceMode,
  theme,
  diagnosticConsoleOpen,
  children,
}: ApplicationFrameProps) {
  useEffect(() => {
    document.documentElement.dataset['theme'] = theme;
  }, [theme]);

  return (
    <ViewerTooltipProvider>
      <div
        data-testid="atlas-app"
        data-layout-mode={layoutMode}
        data-interface-mode={interfaceMode}
        data-theme={theme}
        data-webview-ready-ms={WEBVIEW_READY_MS}
        {...stylex.props(
          styles.root,
          diagnosticConsoleOpen && styles.rootWithJournal,
          interfaceMode === 'spatial' && styles.spatialRoot,
          interfaceMode === 'spatial' && diagnosticConsoleOpen && styles.spatialRootWithJournal,
          theme === 'light' && viewerLightTheme,
        )}
      >
        {children}
      </div>
    </ViewerTooltipProvider>
  );
}
