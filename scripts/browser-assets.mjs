import {cp, mkdir, readFile, writeFile} from 'node:fs/promises';
import {existsSync} from 'node:fs';
import {resolve, join} from 'node:path';
import {spawnSync} from 'node:child_process';

function createZip(sourceDir, zipPath) {
  if (process.platform === 'win32') {
    const escapedDest = zipPath.replace(/'/g, "''");
    const result = spawnSync(
      'powershell.exe',
      [
        '-NoProfile',
        '-NonInteractive',
        '-Command',
        `Compress-Archive -Path '*' -DestinationPath '${escapedDest}' -Force`,
      ],
      {cwd: sourceDir, stdio: 'inherit'},
    );
    if (result.status !== 0) {
      throw new Error(`Windows Compress-Archive failed for ${zipPath}`);
    }
  } else {
    const result = spawnSync('zip', ['-q', '-r', zipPath, '.'], {cwd: sourceDir, stdio: 'inherit'});
    if (result.status !== 0) {
      throw new Error('Extension packaging requires the zip development tool');
    }
  }
  if (!existsSync(zipPath)) {
    throw new Error(`Expected extension archive not created: ${zipPath}`);
  }
}

const root = resolve('browser-extension');
const output = resolve('apps/desktop/browser-extension');
const target = resolve(process.env.CARGO_TARGET_DIR ?? 'target');
await mkdir(output, {recursive: true});
for (const family of ['chromium', 'firefox']) {
  const directory = join(output, family);
  await mkdir(directory, {recursive: true});
  await cp(join(root, 'shared'), directory, {recursive: true, force: true});
  const manifest = JSON.parse(await readFile(join(root, family, 'manifest.json'), 'utf8'));
  manifest.icons = {'128': 'icon.png'};
  await cp(resolve('apps/desktop/icons/icon.png'), join(directory, 'icon.png'), {force: true});
  await writeFile(join(directory, 'manifest.json'), JSON.stringify(manifest, null, 2));
  const zipPath = join(output, `HAOPaper-${family}.zip`);
  createZip(directory, zipPath);
}
await cp(join(root, 'installation.html'), join(output, 'installation.html'), {force: true});
const bundled = join(target, 'x86_64-pc-windows-msvc', 'release', 'browser-extension');
await mkdir(bundled, {recursive: true});
await cp(output, bundled, {recursive: true, force: true});
