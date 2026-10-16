import { readFile } from 'node:fs/promises';

const files = {
  browseContract: 'packages/contracts/src/browse.ts',
  mediaContract: 'packages/contracts/src/media.ts',
  app: 'apps/desktop/src/app.tsx',
  previewPipeline: 'apps/desktop/src/hooks/use-media-preview-pipeline.ts',
  mediaService: 'apps/desktop/src/services/media-worker-service.ts',
  libraryService: 'apps/desktop/src/services/library-service.ts',
  desktopCommands: 'apps/desktop/src-tauri/src/lib.rs',
  libraryCommands: 'apps/desktop/src-tauri/src/library_commands.rs',
  sourceQueryContract: 'packages/contracts/src/source-query.ts',
  sourceScanContract: 'packages/contracts/src/source-scan.ts',
  sourceQueryCommands: 'apps/desktop/src-tauri/src/source_query_commands.rs',
  mediaHost: 'apps/desktop/src-tauri/src/media_worker_host.rs',
};

const source = Object.fromEntries(
  await Promise.all(Object.entries(files).map(async ([name, path]) => [name, await readFile(path, 'utf8')])),
);

requireIncludes(source.browseContract, 'locationKey: Schema.UUID', files.browseContract);
requireExcludes(source.browseContract, 'absolutePath', files.browseContract);
requireExcludes(source.app, 'absolutePath', files.app);
requireExcludes(source.previewPipeline, 'absolutePath', files.previewPipeline);
requireIncludes(source.previewPipeline, 'locationKey: asset.locationKey', files.previewPipeline);

const submitPreview = functionSignature(source.mediaHost, 'media_worker_submit_preview');
requireIncludes(submitPreview, 'asset_id: Uuid', 'media_worker_submit_preview signature');
requireIncludes(submitPreview, 'location_key: Uuid', 'media_worker_submit_preview signature');
for (const forbidden of ['path:', 'absolute_path', 'relative_path', 'file_id']) {
  requireExcludes(submitPreview, forbidden, 'media_worker_submit_preview signature');
}

const scanFolder = functionSignature(source.libraryCommands, 'library_scan_folder');
requireIncludes(scanFolder, 'folder_grant_id: String', 'library_scan_folder signature');
requireExcludes(scanFolder, 'path:', 'library_scan_folder signature');
for (const command of ['library_scan_source', 'library_source_scan_snapshot', 'library_cancel_source_scan']) {
  const signature = functionSignature(source.libraryCommands, command);
  for (const forbidden of ['path:', 'absolute_path', 'pixels', 'base64'])
    requireExcludes(signature, forbidden, `${command} signature`);
  requireIncludes(source.desktopCommands, `${command},`, files.desktopCommands);
}
requireIncludes(source.sourceScanContract, 'generationId: Schema.UUID', files.sourceScanContract);
requireExcludes(source.sourceScanContract, 'absolutePath', files.sourceScanContract);

requireIncludes(source.mediaService, 'assetId: string;', files.mediaService);
requireIncludes(source.mediaService, 'locationKey: string;', files.mediaService);
requireExcludes(source.mediaService, 'absolutePath', files.mediaService);
requireIncludes(source.libraryService, 'folderGrantId,', files.libraryService);
requireExcludes(
  source.libraryService,
  'invoke<string | null>(LIBRARY_COMMANDS.chooseFolder, {',
  files.libraryService,
);

requireExcludes(source.mediaContract, 'mappingName', files.mediaContract);
requireExcludes(source.mediaContract, 'executablePath', files.mediaContract);
requireExcludes(source.mediaContract, 'leaseDirectory', files.mediaContract);
requireExcludes(source.mediaContract, 'lastError', files.mediaContract);
requireIncludes(source.mediaHost, 'lease.mapping_name.clear();', files.mediaHost);
requireExcludes(source.mediaHost, 'pub executable_path:', files.mediaHost);
requireExcludes(source.mediaHost, 'pub lease_directory:', files.mediaHost);
requireIncludes(source.desktopCommands, 'library_choose_folder,', files.desktopCommands);
for (const command of ['library_consume_source_intake', 'library_capture_source_intent']) {
  const signature = functionSignature(source.desktopCommands, command);
  for (const forbidden of ['path:', 'absolute_path', 'pixels', 'base64'])
    requireExcludes(signature, forbidden, `${command} signature`);
  requireIncludes(source.desktopCommands, `${command},`, files.desktopCommands);
}
requireIncludes(source.sourceQueryContract, 'itemId: Schema.UUID', files.sourceQueryContract);
requireExcludes(source.sourceQueryContract, 'absolutePath', files.sourceQueryContract);
for (const command of [
  'library_choose_catalog_sources',
  'library_browse_source_query',
  'library_search_source_query',
  'library_reconcile_source_query_selection',
  'library_choose_folders',
  'library_prepare_source_folders',
  'library_discard_folder_grant',
]) {
  const signature = functionSignature(source.sourceQueryCommands, command);
  for (const forbidden of ['path:', 'absolute_path', 'pixels', 'base64']) {
    requireExcludes(signature, forbidden, `${command} signature`);
  }
  requireIncludes(source.desktopCommands, `${command},`, files.desktopCommands);
}

console.log(
  'Location boundary validated: opaque folder grants and assetId + locationKey cross Tauri; native paths and lease mappings remain private.',
);

function functionSignature(text, name) {
  const match = text.match(new RegExp(`(?:pub\\s+)?(?:async\\s+)?fn\\s+${name}\\s*\\(([\\s\\S]*?)\\)\\s*->`));
  if (!match) throw new Error(`Cannot find public function signature for ${name}`);
  return match[1];
}

function requireIncludes(text, expected, label) {
  if (!text.includes(expected))
    throw new Error(`${label} is missing required contract ${JSON.stringify(expected)}`);
}

function requireExcludes(text, forbidden, label) {
  if (text.includes(forbidden))
    throw new Error(`${label} exposes forbidden contract ${JSON.stringify(forbidden)}`);
}
