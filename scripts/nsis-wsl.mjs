import {copyFile, cp, mkdtemp, readFile, rm, stat, writeFile} from 'node:fs/promises';
import {basename, dirname, join, resolve} from 'node:path';
import {tmpdir} from 'node:os';
import {spawnSync} from 'node:child_process';

// NSIS mmap(MAP_SHARED) is unavailable for some DrvFS files. Only packaging inputs
// move to the Linux filesystem; the application has no dependency on this helper.
const [compiler, ...args] = process.argv.slice(2);
const scriptIndex = args.findIndex(arg => arg.endsWith('.nsi'));
if (scriptIndex < 0) process.exit(spawnSync(compiler, args, {stdio: 'inherit'}).status ?? 1);
const original = resolve(args[scriptIndex]);
const staging = await mkdtemp(join(tmpdir(), 'haopaper-nsis-'));
try {
  await cp(dirname(original), staging, {recursive: true});
  let source = await readFile(original, 'utf8');
  const paths = [...new Set([...source.matchAll(/"(\/[^"\r\n]+)"/g)].map(m => m[1]))];
  for (const [i, path] of paths.entries()) {
    const info = await stat(path).catch(() => null);
    if (!info) continue; // NSIS flags such as /oname are not filesystem paths.
    const target = join(staging, `input-${i}`, basename(path));
    await cp(path, target, {recursive: true});
    source = source.replaceAll(`"${path}"`, `"${target}"`);
  }
  const output = source.match(/^!define OUTFILE "([^"\r\n]+)"/m)?.[1];
  if (!output || basename(output) !== output) throw new Error('Unexpected Tauri NSIS output path');
  const stagedScript = join(staging, basename(original));
  await writeFile(stagedScript, source);
  args[scriptIndex] = stagedScript;
  const result = spawnSync(compiler, args, {cwd: staging, stdio: 'inherit'});
  if (result.status === 0) await copyFile(join(staging, output), join(dirname(original), output));
  process.exitCode = result.status ?? 1;
} finally {
  await rm(staging, {recursive: true, force: true});
}
