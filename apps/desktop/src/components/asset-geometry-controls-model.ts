export interface AssetGeometryControlsPresentation {
  readonly visible: boolean;
  readonly heading: string;
}

export function assetGeometryControlsPresentation(
  editingControlsVisible: boolean,
  rotationControlsVisible: boolean,
): AssetGeometryControlsPresentation {
  if (editingControlsVisible && rotationControlsVisible) {
    return { visible: true, heading: 'Rotation et retouche non destructives' };
  }
  if (rotationControlsVisible) {
    return { visible: true, heading: 'Rotation non destructive' };
  }
  if (editingControlsVisible) {
    return { visible: true, heading: 'Retouche non destructive' };
  }
  return { visible: false, heading: '' };
}
