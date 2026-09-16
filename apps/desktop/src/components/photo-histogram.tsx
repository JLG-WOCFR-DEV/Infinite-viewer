import type { PhotoHistogram } from '@infinite-viewer/contracts';
import { viewerTokens } from '@infinite-viewer/ui/tokens.stylex';
import * as stylex from '@stylexjs/stylex';

import {
  PHOTO_HISTOGRAM_VIEW_HEIGHT,
  PHOTO_HISTOGRAM_VIEW_WIDTH,
  hasPhotoHistogram,
  histogramBarHeights,
  histogramPolyline,
} from '../photo-histogram-model';

interface PhotoHistogramChartProps {
  readonly histogram: PhotoHistogram | null | undefined;
}

const styles = stylex.create({
  root: {
    margin: '0 12px 12px',
    padding: 0,
  },
  chart: {
    display: 'block',
    width: '100%',
    height: 36,
    color: viewerTokens.textMuted,
  },
});

export function PhotoHistogramChart({ histogram }: PhotoHistogramChartProps) {
  if (!hasPhotoHistogram(histogram)) return null;
  const width = PHOTO_HISTOGRAM_VIEW_WIDTH;
  const height = PHOTO_HISTOGRAM_VIEW_HEIGHT;
  const lumaHeights = histogramBarHeights(histogram.luma, height);
  const step = width / lumaHeights.length;
  return (
    <figure data-testid="inspector-histogram" aria-label="Histogramme" {...stylex.props(styles.root)}>
      <svg
        viewBox={`0 0 ${width} ${height}`}
        preserveAspectRatio="none"
        aria-hidden="true"
        {...stylex.props(styles.chart)}
      >
        {lumaHeights.map((bar, index) => (
          <rect
            key={`luma-bin-${String(index)}`}
            x={index * step}
            y={height - bar}
            width={Math.max(step, 1)}
            height={bar}
            fill="currentColor"
            opacity={0.28}
          />
        ))}
        <path
          d={histogramPolyline(histogram.red, width, height)}
          fill="none"
          stroke="#b4534a"
          strokeWidth="1"
        />
        <path
          d={histogramPolyline(histogram.green, width, height)}
          fill="none"
          stroke="#4d7c4a"
          strokeWidth="1"
        />
        <path
          d={histogramPolyline(histogram.blue, width, height)}
          fill="none"
          stroke="#3d6a8a"
          strokeWidth="1"
        />
      </svg>
    </figure>
  );
}
