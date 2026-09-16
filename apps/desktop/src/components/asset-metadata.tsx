import type { BrowseAsset, LayoutMode, PhotoInspectInfo } from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';

import { CROP_PRESETS, isCropPresetActive } from '../geometry-model';
import {
  formatFileSize,
  formatModifiedAt,
  formatTakenAt,
  inspectField,
  layoutModeLabel,
} from './asset-metadata-model';
import { InspectorNote } from './inspector-note';
import { PhotoHistogramChart } from './photo-histogram';

interface AssetMetadataProps {
  readonly asset: BrowseAsset | null;
  readonly displayAsset: BrowseAsset | null;
  readonly selectionCount: number;
  readonly layoutMode: LayoutMode;
  readonly inspectInfo?: PhotoInspectInfo | null;
}

const styles = stylex.create({
  inspectorName: {
    margin: '0 12px 4px',
    overflow: 'hidden',
    color: viewerTokens.text,
    fontSize: viewerTokens.fontSizeBody,
    fontWeight: 620,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  inspectorPath: {
    margin: '0 12px 14px',
    overflow: 'hidden',
    color: viewerTokens.textMuted,
    fontFamily: viewerTokens.fontMono,
    fontSize: viewerTokens.fontSizeCaption,
    textOverflow: 'ellipsis',
    whiteSpace: 'nowrap',
  },
  selectionNote: {
    margin: '0 12px 12px',
    color: viewerTokens.textMuted,
    fontSize: viewerTokens.fontSizeCaption,
    lineHeight: 1.4,
  },
  definitionList: {
    display: 'grid',
    gridTemplateColumns: '1fr auto',
    rowGap: 8,
    margin: 0,
    padding: '0 12px',
    fontSize: viewerTokens.fontSizeLabel,
  },
  term: {
    color: viewerTokens.textMuted,
  },
  value: {
    margin: 0,
    color: viewerTokens.text,
    fontFamily: viewerTokens.fontMono,
  },
});

function formatDimensions(asset: BrowseAsset | null): string {
  if (!asset?.width || !asset.height) {
    return '—';
  }
  const [width, height] =
    asset.quarterTurns % 2 === 1 ? [asset.height, asset.width] : [asset.width, asset.height];
  return `${width.toLocaleString('fr-FR')} × ${height.toLocaleString('fr-FR')}`;
}

function formatCrop(asset: BrowseAsset | null): string {
  if (!asset) return '—';
  if (!asset.crop || isCropPresetActive(asset, null)) return 'Original';
  const preset = CROP_PRESETS.find(
    (entry) => entry.aspectRatio !== null && isCropPresetActive(asset, entry.aspectRatio),
  );
  return preset?.label ?? 'Personnalisé';
}

export function AssetMetadata({
  asset,
  displayAsset,
  selectionCount,
  layoutMode,
  inspectInfo = null,
}: AssetMetadataProps) {
  return (
    <>
      {asset ? (
        <>
          <p data-testid="inspector-name" {...stylex.props(styles.inspectorName)}>
            {asset.fileName}
          </p>
          <p {...stylex.props(styles.inspectorPath)} title={asset.relativePath}>
            {asset.relativePath}
          </p>
          {selectionCount > 1 ? (
            <p {...stylex.props(styles.selectionNote)}>
              {selectionCount.toLocaleString('fr-FR')} images sélectionnées · le classement et la rotation
              s’appliquent au lot ; le recadrage concerne l’image active.
            </p>
          ) : null}
          <InspectorNote assetId={asset.assetId} />
          <PhotoHistogramChart histogram={inspectInfo?.histogram} />
        </>
      ) : (
        <InspectorNote assetId={null} />
      )}
      <dl {...stylex.props(styles.definitionList)}>
        <dt {...stylex.props(styles.term)}>Éléments</dt>
        <dd {...stylex.props(styles.value)}>{selectionCount}</dd>
        <dt {...stylex.props(styles.term)}>Dimensions</dt>
        <dd {...stylex.props(styles.value)}>{formatDimensions(asset)}</dd>
        <dt {...stylex.props(styles.term)}>Format</dt>
        <dd {...stylex.props(styles.value)}>{asset?.mediaType.toUpperCase() ?? '—'}</dd>
        <dt {...stylex.props(styles.term)}>Disposition</dt>
        <dd {...stylex.props(styles.value)}>{layoutModeLabel(layoutMode)}</dd>
        <dt {...stylex.props(styles.term)}>Rotation</dt>
        <dd data-testid="inspector-rotation-value" {...stylex.props(styles.value)}>
          {asset ? `${asset.quarterTurns * 90}°` : '—'}
        </dd>
        <dt {...stylex.props(styles.term)}>Redressement</dt>
        <dd {...stylex.props(styles.value)}>
          {displayAsset ? `${displayAsset.straightenDegrees.toFixed(1)}°` : '—'}
        </dd>
        <dt {...stylex.props(styles.term)}>Recadrage</dt>
        <dd {...stylex.props(styles.value)}>{formatCrop(displayAsset)}</dd>
        <dt {...stylex.props(styles.term)}>Prise de vue</dt>
        <dd data-testid="inspector-taken-at" {...stylex.props(styles.value)}>
          {formatTakenAt(inspectInfo?.takenAt ?? null)}
        </dd>
        <dt {...stylex.props(styles.term)}>Appareil</dt>
        <dd data-testid="inspector-camera" {...stylex.props(styles.value)}>
          {inspectField(inspectInfo?.camera)}
        </dd>
        <dt {...stylex.props(styles.term)}>Objectif</dt>
        <dd {...stylex.props(styles.value)}>{inspectField(inspectInfo?.lens)}</dd>
        <dt {...stylex.props(styles.term)}>Focale</dt>
        <dd {...stylex.props(styles.value)}>{inspectField(inspectInfo?.focalLength)}</dd>
        <dt {...stylex.props(styles.term)}>Ouverture</dt>
        <dd {...stylex.props(styles.value)}>{inspectField(inspectInfo?.aperture)}</dd>
        <dt {...stylex.props(styles.term)}>Vitesse</dt>
        <dd {...stylex.props(styles.value)}>{inspectField(inspectInfo?.shutter)}</dd>
        <dt {...stylex.props(styles.term)}>ISO</dt>
        <dd {...stylex.props(styles.value)}>{inspectField(inspectInfo?.iso)}</dd>
        <dt {...stylex.props(styles.term)}>Profil</dt>
        <dd {...stylex.props(styles.value)}>{inspectField(inspectInfo?.colorProfile)}</dd>
        <dt {...stylex.props(styles.term)}>Fichier</dt>
        <dd data-testid="inspector-file-size" {...stylex.props(styles.value)}>
          {formatFileSize(inspectInfo?.fileSizeBytes ?? 0)}
        </dd>
        <dt {...stylex.props(styles.term)}>Modifié</dt>
        <dd {...stylex.props(styles.value)}>{formatModifiedAt(inspectInfo?.modifiedAtMs ?? null)}</dd>
      </dl>
    </>
  );
}
