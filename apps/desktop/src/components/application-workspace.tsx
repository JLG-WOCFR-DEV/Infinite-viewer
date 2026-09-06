import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';
import { isTauri } from '@tauri-apps/api/core';
import type { ReactNode } from 'react';

import type { InterfaceMode } from '../stores/use-ui-store';

interface ApplicationWorkspaceProps {
  readonly interfaceMode: InterfaceMode;
  readonly sidebarVisible: boolean;
  readonly inspectorVisible: boolean;
  readonly spatialDockVisible: boolean;
  readonly inspectImmersive: boolean;
  readonly sidebar: ReactNode;
  readonly viewport: ReactNode;
  readonly dock: ReactNode;
  readonly inspector: ReactNode;
}

const styles = stylex.create({
  root: {
    display: 'grid',
    gridTemplateColumns: `${viewerTokens.sidebarWidth} minmax(0, 1fr) ${viewerTokens.inspectorWidth}`,
    minWidth: 0,
    minHeight: 0,
  },
  noSidebar: {
    gridTemplateColumns: `0 minmax(0, 1fr) ${viewerTokens.inspectorWidth}`,
  },
  noInspector: {
    gridTemplateColumns: `${viewerTokens.sidebarWidth} minmax(0, 1fr) 0`,
  },
  noSidePanels: {
    gridTemplateColumns: '0 minmax(0, 1fr) 0',
  },
  spatial: {
    gridTemplateColumns: `${viewerTokens.spatialSidebarWidth} minmax(0, 1fr) ${viewerTokens.spatialInspectorWidth}`,
    gap: 8,
    padding: '0 8px 8px',
  },
  spatialNoSidebar: {
    gridTemplateColumns: `0 minmax(0, 1fr) ${viewerTokens.spatialInspectorWidth}`,
  },
  spatialNoInspector: {
    gridTemplateColumns: `${viewerTokens.spatialSidebarWidth} minmax(0, 1fr) 0`,
  },
  spatialNoSidePanels: {
    gridTemplateColumns: '0 minmax(0, 1fr) 0',
  },
  viewportShell: {
    position: 'relative',
    display: 'grid',
    minWidth: 0,
    minHeight: 0,
    overflow: 'hidden',
  },
  spatialViewportShell: {
    borderWidth: 1,
    borderStyle: 'solid',
    borderColor: viewerTokens.border,
    borderRadius: viewerTokens.radiusLarge,
    backgroundColor: viewerTokens.canvas,
    boxShadow: `0 10px 30px ${viewerTokens.shadow}`,
  },
  nativeViewportShell: {
    backgroundColor: 'transparent',
  },
});

export function ApplicationWorkspace({
  interfaceMode,
  sidebarVisible,
  inspectorVisible,
  spatialDockVisible,
  inspectImmersive,
  sidebar,
  viewport,
  dock,
  inspector,
}: ApplicationWorkspaceProps) {
  const spatial = interfaceMode === 'spatial';

  return (
    <div
      data-testid="application-workspace"
      {...stylex.props(
        styles.root,
        !spatial && !sidebarVisible && inspectorVisible && styles.noSidebar,
        !spatial && sidebarVisible && !inspectorVisible && styles.noInspector,
        !spatial && !sidebarVisible && !inspectorVisible && styles.noSidePanels,
        spatial && styles.spatial,
        spatial && !sidebarVisible && inspectorVisible && styles.spatialNoSidebar,
        spatial && sidebarVisible && !inspectorVisible && styles.spatialNoInspector,
        spatial && !sidebarVisible && !inspectorVisible && styles.spatialNoSidePanels,
      )}
    >
      {sidebar}
      <div
        data-testid="viewport-shell"
        {...stylex.props(
          styles.viewportShell,
          spatial && styles.spatialViewportShell,
          isTauri() && navigator.platform.startsWith('Mac') && styles.nativeViewportShell,
        )}
      >
        {viewport}
        {spatial && spatialDockVisible ? dock : null}
        {!spatial && inspectImmersive ? dock : null}
      </div>
      {inspector}
    </div>
  );
}
