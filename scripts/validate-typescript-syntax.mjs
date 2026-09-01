import { readdir, readFile } from 'node:fs/promises';
import { createRequire } from 'node:module';
import { extname, join, relative } from 'node:path';

const require = createRequire(import.meta.url);
const ts = require('typescript-compiler-api');
const root = process.cwd();
const sourceRoots = ['apps', 'packages', 'scripts', 'tests'];
const ignoredDirectories = new Set(['node_modules', 'dist', 'target', '.git']);
const sourceExtensions = new Set(['.ts', '.tsx']);
const files = [];

async function collect(directory) {
  // oxlint-disable-next-line eslint/no-await-in-loop -- Recursive traversal is intentionally bounded and deterministic.
  for (const entry of await readdir(directory, { withFileTypes: true })) {
    if (entry.isDirectory() && ignoredDirectories.has(entry.name)) continue;
    const path = join(directory, entry.name);
    if (entry.isDirectory()) {
      // oxlint-disable-next-line eslint/no-await-in-loop -- Depth-first traversal avoids an unbounded directory-read fan-out.
      await collect(path);
    } else if (sourceExtensions.has(extname(entry.name))) {
      files.push(path);
    }
  }
}

for (const sourceRoot of sourceRoots) {
  // oxlint-disable-next-line eslint/no-await-in-loop -- Roots are scanned in a stable order for reproducible diagnostics.
  await collect(join(root, sourceRoot));
}

const failures = [];
for (const file of files.toSorted((left, right) => left.localeCompare(right))) {
  // oxlint-disable-next-line eslint/no-await-in-loop -- Source diagnostics are emitted in stable filename order.
  const source = await readFile(file, 'utf8');
  let diagnostics;
  if (file.endsWith('.d.ts')) {
    const sourceFile = ts.createSourceFile(file, source, ts.ScriptTarget.ES2022, true, ts.ScriptKind.TS);
    diagnostics = sourceFile.parseDiagnostics ?? [];
  } else {
    try {
      diagnostics =
        ts.transpileModule(source, {
          fileName: file,
          reportDiagnostics: true,
          compilerOptions: {
            target: ts.ScriptTarget.ES2022,
            module: ts.ModuleKind.ESNext,
            moduleResolution: ts.ModuleResolutionKind.Bundler,
            jsx: ts.JsxEmit.ReactJSX,
            isolatedModules: true,
            verbatimModuleSyntax: true,
          },
        }).diagnostics ?? [];
    } catch (error) {
      failures.push(`${relative(root, file)} — TypeScript transpiler failure: ${String(error)}`);
      continue;
    }
  }

  for (const diagnostic of diagnostics) {
    if (diagnostic.category !== ts.DiagnosticCategory.Error) continue;
    const message = ts.flattenDiagnosticMessageText(diagnostic.messageText, '\n');
    const location =
      diagnostic.start === undefined
        ? ''
        : (() => {
            const sourceFile = ts.createSourceFile(file, source, ts.ScriptTarget.ES2022, true);
            const { line, character } = sourceFile.getLineAndCharacterOfPosition(diagnostic.start);
            return `:${line + 1}:${character + 1}`;
          })();
    failures.push(`${relative(root, file)}${location} — ${message}`);
  }
}

if (failures.length > 0) {
  console.error(failures.join('\n'));
  process.exitCode = 1;
} else {
  console.log(`TypeScript syntax validated: ${files.length} files (TypeScript ${ts.version}).`);
}
