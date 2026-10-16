import { describe, expect, it } from 'vitest';

import { EMPTY_PHOTO_INSPECT_INFO } from '../services/photo-service';
import {
  captureMetadataRows,
  formatFileSize,
  formatTakenAt,
  hasCaptureFields,
  inspectField,
  layoutModeLabel,
} from './asset-metadata-model';

describe('asset metadata labels', () => {
  it('omits absent capture information while retaining available fields and stable identifiers', () => {
    expect(captureMetadataRows(null)).toEqual([]);
    expect(captureMetadataRows(EMPTY_PHOTO_INSPECT_INFO)).toEqual([]);
    expect(
      captureMetadataRows({ ...EMPTY_PHOTO_INSPECT_INFO, camera: 'Camera', fileSizeBytes: 2048 }),
    ).toEqual([
      { label: 'Appareil', value: 'Camera', testId: 'inspector-camera' },
      { label: 'Fichier', value: '2 Ko', testId: 'inspector-file-size' },
    ]);
  });
  it('translates layout modes and formats capture fields', () => {
    expect(layoutModeLabel('focus')).toBe('Photo');
    expect(layoutModeLabel('grid')).toBe('Grille');
    expect(formatTakenAt('2024-09-15T20:30:01')).toBe('15/09/2024 20:30');
    expect(formatTakenAt(null)).toBe('—');
    expect(formatFileSize(0)).toBe('—');
    expect(formatFileSize(2048)).toBe('2 Ko');
    expect(inspectField(null)).toBe('—');
    expect(hasCaptureFields(null)).toBe(false);
    expect(hasCaptureFields(EMPTY_PHOTO_INSPECT_INFO)).toBe(false);
    expect(hasCaptureFields({ ...EMPTY_PHOTO_INSPECT_INFO, camera: 'Apple iPhone 15 Pro' })).toBe(true);
  });
});
