import {spawnSync} from 'node:child_process';
import {existsSync} from 'node:fs';
import {fileURLToPath} from 'node:url';
import path from 'node:path';

const root=path.resolve(path.dirname(fileURLToPath(import.meta.url)),'..');
const local=path.join(root,'.tools',process.platform==='win32'?'trunk.exe':'trunk');
const trunk=existsSync(local)?local:'trunk';
const mode=process.argv[2]==='serve'?'serve':'build';
const result=spawnSync(trunk,[mode,...(mode==='build'?['--release']:[]),'--config',path.join(root,'apps/ui/Trunk.toml')],{
  cwd:root,stdio:'inherit',env:{...process.env,NO_COLOR:'true'}
});
if(result.error){console.error(result.error.message);process.exit(1);}
process.exit(result.status??1);
