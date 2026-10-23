import {cp, mkdir, readFile, rm, writeFile} from 'node:fs/promises';
import {resolve, join} from 'node:path';
import {spawnSync} from 'node:child_process';

const root=resolve('browser-extension');
const output=resolve('apps/desktop/browser-extension');
const target=resolve(process.env.CARGO_TARGET_DIR??'target');
await mkdir(output,{recursive:true});
for(const family of ['chromium','firefox']) {
  const directory=join(output,family);
  await rm(directory,{recursive:true,force:true});
  await cp(join(root,'shared'),directory,{recursive:true});
  const manifest=JSON.parse(await readFile(join(root,family,'manifest.json'),'utf8'));
  manifest.icons={'128':'icon.png'};
  await cp(resolve('apps/desktop/icons/icon.png'),join(directory,'icon.png'));
  await writeFile(join(directory,'manifest.json'),JSON.stringify(manifest,null,2));
  const zipPath=join(output,`HAOPaper-${family}.zip`);
  await rm(zipPath,{force:true});
  const result=spawnSync('zip',['-q','-r',zipPath,'.'],{cwd:directory,stdio:'inherit'});
  if(result.status!==0)throw new Error('Extension packaging requires the zip development tool');
}
await cp(join(root,'installation.html'),join(output,'installation.html'));
const bundled=join(target,'x86_64-pc-windows-msvc','release','browser-extension');
await mkdir(bundled,{recursive:true});
await cp(output,bundled,{recursive:true});
