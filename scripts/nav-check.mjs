// HAOPaper 导航点击检查：在真实 Leptos UI（stub 后端）上逐项点击侧栏导航，
// 验证主区标题与高亮是否随之切换。产物：.impeccable/review/nav-check/*.png + report.json
import {chromium} from 'playwright-core';
import {createServer} from 'node:http';
import {readFileSync, existsSync, mkdirSync, writeFileSync} from 'node:fs';
import {extname, join, resolve, sep} from 'node:path';
import {fileURLToPath} from 'node:url';

const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
const dist = join(root, 'dist');

const at = (day, time) => `2026-11-0${day}T${time}:00+08:00`;
const usage = {model_calls: 1284, input_tokens: 2810400, output_tokens: 196300, remote_jobs: 38, compute_seconds: 165600};
const project = {id: 'p1', title: '高熵合金再结晶中的晶界偏析与脆化', brief: ' CoCrNi 体系中溶质偏析对晶界内聚强度的影响。', revision: 3, created_at: at(12, '09:20'), updated_at: at(1, '12:40'), archived: false, active_run_id: 'r1'};
const run = {id: 'r1', project_id: 'p1', research_revision: 3, stage: 'SIMULATION_EXECUTION', status: 'RUNNING', reason: null, outcome: null, iteration_count: 2, created_at: at(12, '09:24'), updated_at: at(1, '12:40'), owner_id: 'local', owner_generation: 1, handed_off: false, recovery_pending: false, usage};
const stageProgress = [['PROJECT_INTAKE','completed'],['PAPER_INGESTION','completed'],['EVIDENCE_MAPPING','completed'],['RESEARCH_LANDSCAPE','completed'],['PROBLEM_DISCOVERY','completed'],['IDEA_GENERATION','completed'],['LITERATURE_VERIFICATION','completed'],['NOVELTY_REVIEW','reused'],['MODEL_DEBATE','completed'],['IDEA_SELECTION','completed'],['THEORY_FORMULATION','completed'],['THEORY_VERIFICATION','awaiting_review'],['EXPERIMENT_DESIGN','completed'],['SIMULATION_DESIGN','completed'],['SIMULATION_IMPLEMENTATION','completed'],['SIMULATION_EXECUTION','running'],['SIMULATION_REVIEW','queued'],['RESEARCH_ITERATION','not_started'],['FINAL_VALIDATION','not_started'],['RESEARCH_PACKAGE','not_started'],['CLOSED','not_started']].map(([stage,status])=>({stage,status}));
const record = (id, kind, title, body, evidence_kind = 'literature') => ({id, project_id: 'p1', run_id: 'r1', branch_id: null, revision: 1, research_revision: 3, kind, title, body, evidence_kind, applicability: 'current', source_refs: [{id:'rec-1',revision:1}], attempt_id: null, created_at: at(1,'10:12')});
const records = [
  record('rec-1','prior_work','Devaraj et al. 2022 · 溶质偏析与晶界内聚',{summary:'三维原子探针证明 Co 与 Ni 在孪晶界处共存偏析。',text:'...',doi:'10.1038/s41563-022-01234-5',year:2022}),
  record('rec-3','evidence_claim','偏析降低晶界内聚强度约 12%',{summary:'一致结论。',quote:'Grain boundary cohesion drops by roughly 12%.',page:7,source_title:'Devaraj et al. 2022'}),
  record('rec-4','candidate_idea','浓度依赖的溶质拖曳项可以解释织构偏差',{summary:'...',novelty:'needs_evidence',votes:3}),
  record('rec-6','theory_package','理论包：偏析依赖的晶界迁移模型',{summary:'4 条主张、2 项待证义务。',claims:4,proofs_pending:2}),
];
const artifact = (id, name, path, kind, size) => ({id, project_id:'p1', run_id:'r1', branch_id:null, revision:1, research_revision:3, relative_path:path, original_name:name, media_type:'application/pdf', size, kind, attempt_id:null, source:'MinerU', created_at:at(1,'09:30')});
const branch = {id:'b1', project_id:'p1', run_id:'r1', parent_id:null, title:'无钴对照', hypothesis:'去除 Co 后偏析驱动的脆化显著减弱。', falsifier:'若断裂韧性不变则证伪。', status:'active', research_revision:3, score:0.62, metric:'fracture_toughness', dev_metric:0.61, test_metric:0.62, trunk_metric:0.55, merge_margin:0.07, held_out_ref:null, test_locked_at:at(1,'10:00'), evidence_refs:[], execution:null, evaluation:null, merge_reason:null, prune_reason:null, created_at:at(12,'18:00'), updated_at:at(1,'11:00')};
const noProject = process.argv.includes('--no-project');
const workspace = noProject
  ? {contract_version:1, projects:[], runs:[], active_projects:0, max_active_projects:2, last_event:0, data_directory:'C:/Users/researcher/AppData/Local/HAOPaper/data', instance_id:'local'}
  : {contract_version:1, projects:[project], runs:[run], active_projects:1, max_active_projects:2, last_event:0, data_directory:'C:/Users/researcher/AppData/Local/HAOPaper/data', instance_id:'local'};
const snapshot = {project, run, stage_progress:stageProgress, branches:[branch], pivot_decisions:[], tasks:[], records, artifacts:[artifact('a1','devaraj-2022.pdf','sources/devaraj-2022.pdf','pdf',3412004)], messages:[], last_event:0, record_counts:{prior_work:1,evidence_claim:1,candidate_idea:1,theory_package:1}};
const settings = {revision:7, max_active_projects:2, max_model_requests:3, max_remote_jobs:2, theme:'light', backup_directory:null, automatic_backup:true, git_mode:'auto_checkpoint', browser:{default_browser:'edge'}, proxy:{enabled:false,host:'127.0.0.1',port:7890}, providers:[], routes:[], services:[], judgment_providers:[], compute_targets:[], default_compute_target:null, default_language:'python'};
const fixtures = {workspace, project:snapshot, read_settings:settings, save_settings:settings, records:{items:records,total:4,offset:0,limit:50}, record:records[0], policies:[], branch_tree:[branch], project_actions:[], backups:[], recovery_state:{state:'ready',detail:null}, recovery_preflight:{ready:true,checks:[],message:'恢复预检通过'}, browser_status:{installed:true,automation_ready:true,reason:null,default_browser:'edge',host_version:'0.1.0',native_host_connected:true}, browser_actions:[], literature_repair_queue:[], paper_meta_list:[], annotations:[], research_unknown_actions:[], experiment_summaries:[], policy_variants:[], export_result:{files:[],path:'D:/HAOPaper/export'}, messages:{items:[],total:0}};
const stub = `<script>
window.__SHOT={log:[]};
const F=${JSON.stringify(fixtures)};
const defaults={records:[],project_actions:[],branch_tree:[],policies:[],backups:[],browser_actions:[],literature_repair_queue:[],paper_meta_list:[],annotations:[],tasks:[],research_unknown_actions:[],experiment_summaries:[]};
window.__TAURI__={core:{invoke:async(name,args)=>{
  const cmd=args&&args.envelope?args.envelope.command:args;
  const type=cmd&&cmd.type?cmd.type:name;
  window.__SHOT.log.push(type);
  if(type in F)return type==='read_settings'?{...F.read_settings,theme:localStorage.getItem('haopaper-theme')||'light'}:F[type];
  if(type in defaults)return defaults[type];
  return null;
}},event:{listen:async(_e,cb)=>{window.__SHOT.fire=cb;return{unlisten(){}};}}};
<\/script>`;
const mime = {'.html':'text/html; charset=utf-8','.js':'text/javascript','.wasm':'application/wasm','.css':'text/css'};
const server = createServer(async (req,res)=>{
  const path = req.url.split('?')[0];
  try {
    if (path==='/style.css') { const css=readFileSync(join(root,'apps/ui/style.css')); res.writeHead(200,{'Content-Type':'text/css','Cache-Control':'no-store'}); return res.end(css); }
    const file = join(dist, path==='/'?'index.html':path.slice(1));
    if (!file.startsWith(dist+sep) || !existsSync(file)) { res.writeHead(404); return res.end('not found'); }
    if (path.endsWith('.html') || path==='/') {
      let html = readFileSync(file,'utf8').replace(/\sintegrity="[^"]*"/g,'');
      html = html.replace('</head>', `${stub}</head>`);
      res.writeHead(200,{'Content-Type':'text/html; charset=utf-8','Cache-Control':'no-store'});
      return res.end(html);
    }
    res.writeHead(200,{'Content-Type': mime[extname(file)] ?? 'application/octet-stream'});
    return res.end(readFileSync(file));
  } catch (error) { res.writeHead(500); res.end(String(error)); }
});
await new Promise(r => server.listen(9431, '127.0.0.1', r));
const browser = await chromium.launch({channel:'msedge', args:['--force-device-scale-factor=1']});
const context = await browser.newContext({viewport:{width:1440,height:900}, deviceScaleFactor:1, locale:'zh-CN'});
const tab = await context.newPage();
const problems = [];
tab.on('pageerror', e => problems.push(String(e.message).slice(0,160)));
await tab.addInitScript((withProject) => {
  localStorage.setItem('haopaper-theme','light');
  localStorage.setItem('haopaper-page','overview');
  if (withProject) localStorage.setItem('haopaper-project','p1');
}, !noProject);
await tab.goto(`http://127.0.0.1:${server.address().port}/`, {waitUntil:'load'});
await tab.waitForSelector('.app', {timeout:15000});
await tab.waitForTimeout(900);

const outDir = join(root, '.impeccable', 'review', 'nav-check');
mkdirSync(outDir, {recursive:true});
const results = [];
// 1. Default V1 simple mode: verify clean 5-item sidebar
const simpleCount = await tab.locator('.sidebar .nav-item').count();
results.push({label: 'simple-nav-count', expected: 5, page: simpleCount, heading: `${simpleCount} items`, current: []});
const simpleClicks = [['overview','研究总览'],['papers','文献与 PDF'],['ideas','选题思路'],['reports','成果资料'],['settings','设置']];
for (const [id,label] of simpleClicks) {
  const nav = tab.locator('.nav-item', {hasText: label}).first();
  if (!(await nav.count())) { results.push({label,error:'nav item missing'}); continue; }
  await nav.click();
  await tab.waitForTimeout(450);
  const state = await tab.evaluate(() => ({
    page: localStorage.getItem('haopaper-page'),
    heading: document.querySelector('.page-heading h1')?.textContent?.trim() ?? '',
    current: [...document.querySelectorAll('.nav-item[aria-current="page"]')].map(e => e.textContent.trim()),
    errors: [...document.querySelectorAll('.alert.error')].map(e => e.textContent.trim().slice(0,160)),
  }));
  results.push({label, expected:id, ...state});
  await tab.screenshot({path: join(outDir, `click-${id}.png`)});
}
// 2. Toggle Pro mode via footer button -> verify pro pages appear and navigate cleanly
await tab.locator('.footer-mode-btn').click();
await tab.waitForTimeout(450);
const proClicks = [['theory','理论工作台'],['simulation','仿真中心'],['branches','研究分支'],['policies','策略归档']];
for (const [id,label] of proClicks) {
  const nav = tab.locator('.nav-item', {hasText: label}).first();
  if (!(await nav.count())) { results.push({label,error:'pro nav item missing'}); continue; }
  await nav.click();
  await tab.waitForTimeout(450);
  const state = await tab.evaluate(() => ({
    page: localStorage.getItem('haopaper-page'),
    heading: document.querySelector('.page-heading h1')?.textContent?.trim() ?? '',
    current: [...document.querySelectorAll('.nav-item[aria-current="page"]')].map(e => e.textContent.trim()),
    errors: [...document.querySelectorAll('.alert.error')].map(e => e.textContent.trim().slice(0,160)),
  }));
  results.push({label, expected:id, ...state});
  await tab.screenshot({path: join(outDir, `click-${id}.png`)});
}
// 3. Turn Pro mode back OFF while on policies -> must safely fall back to overview!
await tab.locator('.footer-mode-btn').click();
await tab.waitForTimeout(450);
const fallbackPage = await tab.evaluate(() => localStorage.getItem('haopaper-page'));
results.push({label: 'pro-off-fallback', expected: 'overview', page: fallbackPage, heading: fallbackPage, current: []});
const report = {results, problems:[...new Set(problems)]};
writeFileSync(join(outDir,'report.json'), JSON.stringify(report, null, 2));
let failed = false;
for (const r of results) {
  const ok = r.expected === r.page;
  if (!ok) failed = true;
  console.log(`${ok?'ok':'!!'} ${r.label}: page=${r.page}${ok?'':` (expected ${r.expected})`} heading="${r.heading}" current=[${(r.current||[]).join('|')}]${r.errors?.length?` errors=${r.errors.join(' | ')}`:''}`);
}
console.log(`pageerrors: ${[...new Set(problems)].join(' | ') || 'none'}`);
if (failed || problems.length) process.exitCode = 1;
await browser.close();
server.close(); server.closeAllConnections();
