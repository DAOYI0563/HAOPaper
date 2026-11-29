// HAOPaper UI screenshot harness.
//
// Serves dist/ (the trunk build) with a stubbed window.__TAURI__ so the real Leptos UI
// renders real fixture data in a browser, then screenshots every page.
//
//   node scripts/ui-shot.mjs --label before --theme both --width 1440 --height 900
//
// CSS is taken from apps/ui/style.css (rebuild it first with `npm run css`), so style
// edits show up without recompiling the wasm.
import {chromium} from 'playwright-core';
import {createServer} from 'node:http';
import {readFileSync, existsSync, mkdirSync, writeFileSync} from 'node:fs';
import {extname, join, resolve, sep} from 'node:path';
import {fileURLToPath} from 'node:url';

const root = resolve(fileURLToPath(new URL('..', import.meta.url)));
const dist = join(root, 'dist');
const argv = process.argv.slice(2);
const arg = (name, fallback) => {
  const i = argv.indexOf(`--${name}`);
  return i >= 0 ? argv[i + 1] : fallback;
};
const label = arg('label', 'before');
const themeArg = arg('theme', 'both');
const themes = themeArg === 'both' ? ['light', 'dark'] : [themeArg];
const width = Number(arg('width', 1440));
const height = Number(arg('height', 900));
const allPages = ['overview', 'papers', 'ideas', 'theory', 'simulation', 'reports',
  'branches', 'policies', 'settings', 'backups', 'projects'];
const pages = arg('pages', allPages.join(',')).split(',').filter(Boolean);
const verifySync = argv.includes('--verify-sync');
const syncError = argv.includes('--sync-error');
const outDir = join(root, '.impeccable', 'review', label);
mkdirSync(outDir, {recursive: true});

const at = (day, time) => `2026-11-0${day}T${time}:00+08:00`;
const project = {
  id: 'p1', title: '高熵合金再结晶中的晶界偏析与脆化',
  brief: ' CoCrNi 体系中溶质偏析对晶界内聚强度的影响，需要把文献证据、理论推导与远程仿真的回执串成一条可复核的链条。',
  revision: 3, created_at: at(12, '09:20'), updated_at: at(1, '12:40'), archived: false, active_run_id: 'r1',
};
const usage = {model_calls: 1284, input_tokens: 2810400, output_tokens: 196300, remote_jobs: 38, compute_seconds: 12.75};
const run = {
  id: 'r1', project_id: 'p1', research_revision: 3, stage: 'SIMULATION_EXECUTION', status: 'RUNNING',
  reason: null, outcome: null, iteration_count: 2, created_at: at(12, '09:24'), updated_at: at(1, '12:40'),
  owner_id: 'local', owner_generation: 1, handed_off: false, recovery_pending: false, usage,
};
const stageProgress = [
  ['PROJECT_INTAKE', 'completed'], ['PAPER_INGESTION', 'completed'], ['EVIDENCE_MAPPING', 'completed'],
  ['RESEARCH_LANDSCAPE', 'completed'], ['PROBLEM_DISCOVERY', 'completed'], ['IDEA_GENERATION', 'completed'],
  ['LITERATURE_VERIFICATION', 'completed'], ['NOVELTY_REVIEW', 'reused'], ['MODEL_DEBATE', 'completed'],
  ['IDEA_SELECTION', 'completed'], ['THEORY_FORMULATION', 'completed'], ['THEORY_VERIFICATION', 'awaiting_review'],
  ['EXPERIMENT_DESIGN', 'completed'], ['SIMULATION_DESIGN', 'completed'], ['SIMULATION_IMPLEMENTATION', 'completed'],
  ['SIMULATION_EXECUTION', 'running'], ['SIMULATION_REVIEW', 'queued'], ['RESEARCH_ITERATION', 'not_started'],
  ['FINAL_VALIDATION', 'not_started'], ['RESEARCH_PACKAGE', 'not_started'], ['CLOSED', 'not_started'],
].map(([stage, status]) => ({stage, status}));
const task = (id, stage, kind, status, reason = null) => ({
  id, project_id: 'p1', run_id: 'r1', branch_id: null, research_revision: 3, stage, kind, status,
  input: {detail: '溶质浓度 5%–18%，步长 1200'}, dependencies: [], created_at: at(1, '11:40'),
  updated_at: at(1, '12:38'), reason, attempt_id: null,
});
const tasks = [
  task('t1', 'SIMULATION_EXECUTION', 'simulation_shard', 'RUNNING'),
  task('t2', 'SIMULATION_EXECUTION', 'simulation_shard', 'QUEUED', '等待远程节点空闲槽位'),
  task('t3', 'THEORY_VERIFICATION', 'theory_review', 'FAILED', '证明义务 2 未完成：缺少边界条件的显式假设'),
  task('t4', 'SIMULATION_REVIEW', 'result_review', 'SUCCEEDED'),
];
const record = (id, kind, title, body, evidence_kind = 'literature') => ({
  id, project_id: 'p1', run_id: 'r1', branch_id: null, revision: 1, research_revision: 3, kind, title,
  body, evidence_kind, applicability: 'current', source_refs: [{id: 'rec-1', revision: 1}],
  attempt_id: null, created_at: at(1, '10:12'),
});
const records = [
  record('rec-1', 'prior_work', 'Devaraj et al. 2022 · 溶质偏析与晶界内聚', {
    summary: '通过三维原子探针证明 Co 与 Ni 在孪晶界处共存偏析，内聚强度下降约 12%。',
    text: '作者使用三维原子探针层析与第一性原理计算，量化了 CoCrNi 中溶质偏析对晶界内聚强度的影响。',
    doi: '10.1038/s41563-022-01234-5', year: 2022,
  }),
  record('rec-2', 'prior_work', 'Li et al. 2023 · 再结晶织构演化', {
    summary: '原位 EBSD 观察再结晶形核，未考虑溶质拖曳的浓度依赖。', text: '原位 EBSD 追踪再结晶形核位置，给出织构演化图，但缺少溶质拖曳的浓度依赖项。',
    doi: '10.1016/j.actamat.2023.119001', year: 2023,
  }),
  record('rec-3', 'evidence_claim', '偏析降低晶界内聚强度约 12%', {
    summary: '来自三维原子探针与内聚强度计算的一致结论。', quote: 'Grain boundary cohesion drops by roughly 12% once Co and Ni co-segregate.',
    page: 7, source_title: 'Devaraj et al. 2022',
  }),
  record('rec-4', 'candidate_idea', '浓度依赖的溶质拖曳项可以解释织构偏差', {
    summary: '把偏析浓度写入拖曳项，可预测再结晶织构随成分的偏移方向。', novelty: 'needs_evidence', votes: 3,
  }),
  record('rec-5', 'candidate_idea', '孪晶界与随机晶界的偏析阈值不同', {
    summary: '两类晶界的偏析饱和浓度差异尚未被实测支撑。', novelty: 'unreviewed', votes: 2,
  }),
  record('rec-6', 'theory_package', '理论包：偏析依赖的晶界迁移模型', {
    summary: '4 条主张、2 项待证义务、1 条已被仿真支持。', claims: 4, proofs_pending: 2,
  }),
  record('rec-7', 'experiment_claim_map', '主张—实验映射：偏析浓度 vs 织构偏移', {
    summary: '映射到 3 个仿真分片与 1 组文献观测。', mapped: 3,
  }),
  record('rec-8', 'research_context', '研究上下文摘要（第 3 次修订）', {
    summary: '保留完整引用与阶段门结论，压缩后仍可回溯。',
  }),
];
const artifact = (id, name, path, kind, size) => ({
  id, project_id: 'p1', run_id: 'r1', branch_id: null, revision: 1, research_revision: 3,
  relative_path: path, original_name: name, media_type: kind === 'pdf' ? 'application/pdf' : 'text/plain',
  size, kind, attempt_id: null, source: 'MinerU', created_at: at(1, '09:30'),
});
const artifacts = [
  artifact('a1', 'devaraj-2022.pdf', 'sources/devaraj-2022.pdf', 'source_pdf', 3_412_004),
  artifact('a2', 'li-2023.pdf', 'sources/li-2023.pdf', 'source_pdf', 2_140_880),
  artifact('a3', 'shard-03-metrics.csv', 'sim/shard-03-metrics.csv', 'csv', 81_233),
  artifact('a4', 'segregation.py', 'code/segregation.py', 'code', 12_004),
];
const message = (id, role, content, stage, state = 'completed') => ({
  id, project_id: 'p1', run_id: 'r1', role, content, stage, attachments: [],
  command_id: null, task_id: null, state, created_at: at(1, '12:12'),
});
const messages = [
  message('m1', 'user', '把候选选题按新颖性排序，并标出证据不足的那条。', 'IDEA_GENERATION'),
  message('m2', 'assistant', '已按创新审查结论排序。第 3 条只有仿真回执，缺实测支撑，我标为待补证。', 'IDEA_GENERATION'),
];
const branch = {
  id: 'b1', project_id: 'p1', run_id: 'r1', parent_id: null, title: '无钴对照', hypothesis: '去除 Co 后偏析驱动的脆化显著减弱。',
  falsifier: '若断裂韧性不变则证伪。', status: 'active', research_revision: 3, score: 0.62, metric: 'fracture_toughness',
  dev_metric: 0.61, test_metric: 0.62, trunk_metric: 0.55, merge_margin: 0.07, held_out_ref: null, test_locked_at: at(1, '10:00'),
  evidence_refs: [], execution: null, evaluation: null, merge_reason: null, prune_reason: null,
  created_at: at(12, '18:00'), updated_at: at(1, '11:00'),
};
const workspace = {
  contract_version: 1, projects: [project, {...project, id: 'p2', title: '稳健估计在小样本下的失效模式', revision: 1, archived: false, active_run_id: 'r2', brief: '探索性项目，尚未导入论文。'}],
  runs: [run], active_projects: 2, max_active_projects: 2, last_event: 0,
  data_directory: 'C:/Users/researcher/AppData/Local/HAOPaper/data', instance_id: 'local',
};
const snapshot = {
  project, run, stage_progress: stageProgress, branches: [branch], pivot_decisions: [],
  tasks, records, artifacts, messages, last_event: 0,
  record_counts: {source_paper: 24, prior_work: 128, evidence_claim: 412, candidate_idea: 9, idea_novelty: 9, idea_debate: 2,
    theory_package: 1, proof_obligation: 2, experiment_claim_map: 3, research_context: 1, simulation_job: 3},
};
const model = (id, caps, ctx) => ({id, identity: id, aliases: [], capabilities: caps, capability_checks: {}, context_limit: ctx, parameters: {}});
const settings = {
  revision: 7, max_active_projects: 2, max_model_requests: 3, max_remote_jobs: 2, theme: 'light',
  backup_directory: 'D:/HAOPaper/backups', automatic_backup: true, git_mode: 'auto_checkpoint',
  providers: [
    {id: 'cpa', name: 'CPA 网关', revision: 3, enabled: true, protocol: 'openai_chat_completions',
      base_url: 'https://cpa.zhidai.com/v1', endpoint: null, credential_ref: 'cpa-key', auth_header: null,
      extra_headers: {}, secret_headers: {},
      models: [model('gpt-5', ['chat', 'reasoning'], 200000), model('claude-sonnet', ['chat'], 180000)],
      models_endpoint: null, anthropic_version: null},
    {id: 'local', name: '本地 vLLM', revision: 1, enabled: false, protocol: 'openai_responses',
      base_url: 'http://127.0.0.1:8000/v1', endpoint: null, credential_ref: null, auth_header: null,
      extra_headers: {}, secret_headers: {}, models: [model('qwen-local', ['chat'], 32768)],
      models_endpoint: null, anthropic_version: null},
  ],
  routes: [
    {id: 'route-theory', revision: 2, project_id: null, stage: 'THEORY_FORMULATION', role: null,
      primary: {provider_id: 'cpa', model: 'gpt-5'}, fallbacks: [{provider_id: 'cpa', model: 'claude-sonnet'}],
      required_capabilities: ['chat'], system_prompt: '', parameters: {}},
    {id: 'route-debate', revision: 1, project_id: null, stage: 'MODEL_DEBATE', role: null,
      primary: {provider_id: 'cpa', model: 'claude-sonnet'}, fallbacks: [], required_capabilities: [],
      system_prompt: '', parameters: {}},
  ],
  services: [
    {id: 'mineru', kind: 'mineru', name: 'MinerU', base_url: 'http://oxr.example.com/mineru', credential_ref: 'mineru-key', enabled: true, options: {}},
    {id: 'sciverse', kind: 'sciverse', name: 'SciVerse', base_url: 'https://api.sciverse.test', credential_ref: 'sciverse-key', enabled: true, options: {}},
  ],
  judgment_providers: [{id: 'jev', name: '判定服务', preset: 'custom', revision: 1, enabled: true, protocol: 'typesafe_systemone',
    base_url: 'http://127.0.0.1:9009', endpoint: null, model: 'jev-1', credential_ref: 'jev-key', auth_header: null,
    auth_scheme: 'Bearer', extra_headers: {}, secret_headers: {}, provider_options: {}, models_endpoint: null,
    models_format: 'auto', literature_ranking: true, evidence_prescreen: false}],
  compute_targets: [{id: 'lab-node-2', name: 'lab-node-2', host: '10.10.4.22', port: 22, user: 'researcher',
    auth_method: 'key', credential_ref: 'lab-key', known_host_key: null, work_directory: '/srv/haopaper', backend: 'ssh',
    jump_target: null, max_jobs: 4, cpus_per_job: 8, memory_mb: 32768, gpu_devices: ['0', '1'],
    runtime_profiles: [{id: 'py311', language: 'python', executable: 'python3.11', uv_executable: null,
      environment_directory: '/srv/haopaper/.venv', revision: 1, version: '3.11.9', uv_version: null,
      checked_at: at(1, '09:00'), ready: true, required_toolboxes: [], reason: null}]}],
  default_compute_target: 'lab-node-2', default_language: 'python',
};

const repairFailures = [];
const fixtures = {
  workspace, project: snapshot, read_settings: settings, save_settings: settings,
  records: {items: records.slice(0, 5), total: 128, offset: 0, limit: 50}, record: records[0], policies: [],
  policy_evaluation_status: {state: 'idle', progress: 0, message: null},
  branch_tree: [branch],
  project_actions: {
    stage_label: '仿真运行', status_label: '运行中', repair_count: repairFailures.length,
    primary_page: 'theory',
    reason: '理论复核仍有 1 条证明义务待补充显式边界条件假设。',
    next_action: '建议先在「理论工作台」补全证明义务 2，同时等待远程节点 shard-03 返回指标。',
    tasks: [{id: 't3', kind: 'theory_review', status: 'FAILED', page: 'theory', reason: '证明义务 2 缺少边界条件显式假设'}],
    decisions: [], audit_findings: [], usage,
  },
  paper_meta_list: [
    {paper_id: 'a1', tags: ['核心基准', '三维原子探针'], favorite: true, is_read: true},
    {paper_id: 'a2', tags: ['原位EBSD'], favorite: false, is_read: false},
  ],
  backups: [],
  recovery_state: {state: 'ready', detail: null},
  recovery_preflight: {ready: true, checks: [], message: '恢复预检通过'},
  browser_status: {installed: true, automation_ready: true, reason: null, default_browser: 'edge', host_version: '0.1.0', native_host_connected: true},
  browser_actions: [], literature_repair_queue: {failures: repairFailures, source_pdfs: artifacts.slice(0, 2)}, research_unknown_actions: [],
  experiment_summaries: [], policy_variants: [], export_result: {files: [], path: 'D:/HAOPaper/export'},
  paper_hub_env: {paper_search_cli: 'paper-search.cmd', sciverse_ready: true, ego_browser_path: 'C:/Users/researcher/.local/share/ego/active_version_dir/ego-browser.exe', las_portal_url: 'https://www.las.ac.cn/front/dataCenter/literatureAcquisition'},
  paper_hub_search: {mode: 'sciverse_semantic', engine: 'SciVerse 语义 RAG', total: 2, note: '命中条目均带原文偏移量，点「在线精读」可直接展开完整正文', papers: [
    {id: 'doc-1', title: 'Grain Boundary Co-Segregation and Cohesion Drop in CoCrNi Medium-Entropy Alloys', authors: ['A. Devaraj', 'Y. Li', 'X. Zhang'], year: 2022, journal: 'Nature Materials', doi: '10.1038/s41563-022-01234-5', pmid: null, arxiv_id: null, doc_id: 'doc-1', unique_id: 'u-1', url: 'https://www.nature.com/articles/s41563-022-01234-5', pdf_url: null, abstract_text: 'Three-dimensional atom probe tomography reveals Co/Ni co-segregation at twin boundaries.', snippet: 'Grain boundary cohesion drops by roughly 12% once Co and Ni co-segregate at Σ3 twin boundaries under annealing.', offset: 14200, page_no: 7, citation_count: 184, source: 'sciverse_semantic', is_content_accessible: true, vendor: {name: 'Nature', las_tile: 'Nature', hint: '开放获取文章可直接阅读；订阅文章请在 LAS 页面点 Nature 跳转授权。'}},
    {id: 'doc-2', title: 'Concentration-Dependent Solute Drag During Recrystallization', authors: ['H. Chen', 'M. Wang'], year: 2024, journal: 'Acta Materialia', doi: '10.1016/j.actamat.2024.119402', pmid: null, arxiv_id: null, doc_id: null, unique_id: null, url: 'https://www.sciencedirect.com/science/article/pii/S135964542400102X', pdf_url: null, abstract_text: 'In-situ EBSD tracking of recrystallization nucleation coupled with concentration-dependent solute drag modeling.', snippet: null, offset: null, page_no: null, citation_count: 42, source: 'crossref', is_content_accessible: false, vendor: {name: 'Elsevier ScienceDirect', las_tile: 'Elsevier ScienceDirect', hint: '在 LAS 页面选择 Elsevier ScienceDirect 登录后，同一 CSTCloud 会话通常会自动覆盖 Springer。'}}
  ]},
  paper_hub_journal_metrics: [{journal: 'Nature Materials', status: 'found', impact_factor: '37.2', impact_factor_5y: '41.8', jcr_quartile: 'Q1', jci: '6.94', cas_upgraded: '材料科学1区', cas_top: '材料科学TOP', cas_zone: '1', esi: '材料科学'}],
  paper_hub_read_online: {mode: 'sciverse', title: 'Grain Boundary Co-Segregation and Cohesion Drop in CoCrNi Medium-Entropy Alloys', doc_id: 'doc-1', text: '# Grain Boundary Co-Segregation\n\nThree-dimensional atom probe tomography demonstrates that Co and Ni co-segregate along coherent and incoherent twin boundaries...', offset: 14200, next_offset: 30584, more: true, landing_url: 'https://www.nature.com/articles/s41563-022-01234-5', las_url: 'https://www.las.ac.cn/front/dataCenter/literatureAcquisition', vendor: {name: 'Nature', las_tile: 'Nature', hint: ''}, note: '通过 SciVerse API 直读全文 Markdown（免浏览器授权）'},
};

const stub = `<script>
window.__SHOT={log:[]};
const F=${JSON.stringify(fixtures)};
const defaults={records:[],project_actions:[],branch_tree:[],policies:[],backups:[],browser_actions:[],literature_repair_queue:[],tasks:[],research_unknown_actions:[],experiment_summaries:[]};
window.__TAURI__={
  core:{invoke:async(name,args)=>{
    const cmd=args&&args.envelope?args.envelope.command:args;
    const type=cmd&&cmd.type?cmd.type:name;
    window.__SHOT.log.push(type);
    if (${verifySync} && type === 'read_settings') await new Promise(resolve => setTimeout(resolve, 150));
    if (${verifySync} && type === 'sync_models') {
      if (${syncError}) throw new Error('gateway unavailable');
      const provider = F.read_settings.providers.find(p => p.id === cmd.payload.provider_id);
      if (!provider) throw new Error('provider not found');
      if (!provider.models.some(m => m.id === 'new-live-model')) {
        provider.models.push({id:'new-live-model',identity:'new-live-model',aliases:[],capabilities:['text'],capability_checks:{},context_limit:null,parameters:{}});
      }
      F.read_settings.revision++;
      return {count: provider.models.length, settings: F.read_settings};
    }
    if(type in F)return type==='read_settings'?{...F.read_settings,theme:localStorage.getItem('haopaper-theme')||'light'}:F[type];
    if(type in defaults)return defaults[type];
    return null;
  }},
  event:{listen:async(_e,cb)=>{window.__SHOT.fire=cb;return{unlisten(){}};}}
};
<\/script>`;

const mime = {'.html': 'text/html; charset=utf-8', '.js': 'text/javascript', '.wasm': 'application/wasm', '.css': 'text/css'};
const server = createServer(async (req, res) => {
  const path = req.url.split('?')[0];
  try {
    if (path === '/style.css') {
      const css = readFileSync(join(root, 'apps/ui/style.css'));
      res.writeHead(200, {'Content-Type': 'text/css', 'Cache-Control': 'no-store'});
      return res.end(css);
    }
    const file = join(dist, path === '/' ? 'index.html' : path.slice(1));
    if (!file.startsWith(dist + sep) || !existsSync(file)) {
      res.writeHead(404); return res.end('not found');
    }
    if (path.endsWith('.html') || path === '/') {
      let html = readFileSync(file, 'utf8').replace(/\sintegrity="[^"]*"/g, '');
      html = html.replace('</head>', `${stub}</head>`);
      res.writeHead(200, {'Content-Type': 'text/html; charset=utf-8', 'Cache-Control': 'no-store'});
      return res.end(html);
    }
    res.writeHead(200, {'Content-Type': mime[extname(file)] ?? 'application/octet-stream'});
    return res.end(readFileSync(file));
  } catch (error) {
    res.writeHead(500); res.end(String(error));
  }
});
await new Promise(r => server.listen(Number(arg('port', 9421)), '127.0.0.1', r));

const browser = await chromium.launch({channel: arg('channel', 'msedge'), args: ['--force-device-scale-factor=1']});
const results = [];
for (const theme of themes) {
  const context = await browser.newContext({viewport: {width, height}, deviceScaleFactor: 1, locale: 'zh-CN'});
  for (const page of pages) {
    const tab = await context.newPage();
    const problems = [];
    tab.on('pageerror', e => problems.push(String(e.message).slice(0, 160)));
    await tab.addInitScript(({t, pro}) => {
      localStorage.setItem('haopaper-theme', t);
      localStorage.setItem('haopaper-pro-mode', pro ? '1' : '0');
    }, {t: theme, pro: process.argv.includes('--pro') || verifySync});
    await tab.goto(`http://127.0.0.1:${server.address().port}/`, {waitUntil: 'load'});
    await tab.waitForSelector('.app', {timeout: 15000});
    await tab.evaluate(async p => {
      localStorage.setItem('haopaper-page', p);
      const project = localStorage.getItem('haopaper-project');
      if (!project) localStorage.setItem('haopaper-project', 'p1');
    }, page);
    await tab.reload({waitUntil: 'load'});
    await tab.waitForSelector('.app', {timeout: 15000});
    await tab.waitForTimeout(Number(arg('settle', 700)));
    if (verifySync && page === 'settings') {
      await tab.waitForFunction(() => window.__SHOT.log.filter(type => type === 'sync_models').length === 1, null, {timeout: 5000});
      if (syncError) {
        await tab.getByText('自动同步模型失败', {exact: false}).waitFor({timeout: 5000});
        await tab.getByRole('button', {name: '阶段与角色'}).click();
        await tab.waitForSelector('#route-primary', {timeout: 5000});
        console.log('settings startup with unavailable gateway: passed');
      } else {
        await tab.getByRole('button', {name: '阶段与角色'}).click();
        await tab.waitForSelector('#route-primary option:text("new-live-model")', {state: 'attached', timeout: 5000});
        await tab.getByRole('button', {name: '生成模型'}).click();
        await tab.waitForFunction(() => window.__SHOT.log.filter(type => type === 'sync_models').length === 2, null, {timeout: 5000});
        const providerRow = tab.locator('.provider-row').filter({hasText: 'CPA 网关'});
        await providerRow.getByRole('button', {name: '编辑'}).click();
        await providerRow.getByRole('button', {name: '同步模型列表'}).click();
        await tab.waitForFunction(() => window.__SHOT.log.filter(type => type === 'sync_models').length === 3, null, {timeout: 5000});
        await tab.getByText('已同步 3 个模型', {exact: false}).waitFor({timeout: 5000});
        const savesBefore = await tab.evaluate(() => window.__SHOT.log.filter(type => type === 'save_settings').length);
        await tab.getByRole('button', {name: '保存提供商'}).click();
        await tab.getByText('配置已更新，请重新点击编辑后再保存').waitFor({timeout: 5000});
        const savesAfter = await tab.evaluate(() => window.__SHOT.log.filter(type => type === 'save_settings').length);
        if (savesAfter !== savesBefore) throw new Error('stale provider edit unexpectedly saved');
        await tab.locator('.alert.error button').click();
        console.log('settings startup, automatic sync, model selection and concurrent-edit protection: passed');
      }
      if (problems.length) throw new Error(`settings page errors: ${problems.join(' | ')}`);
    }
    // --scroll N · 粘住的题头要在滚动后仍看得见，所以滚动位也要能拍
    const scrollPx = Number(arg('scroll', 0));
    if (scrollPx > 0) {
      await tab.evaluate(px => { const sc = document.querySelector('.workspace-main') || document.scrollingElement; if (sc.scrollTo) sc.scrollTo(0, px); else sc.scrollTop = px; }, scrollPx);
      await tab.waitForTimeout(150);
    }
    const shot = join(outDir, `${page}.${theme}.png`);
    await tab.screenshot({path: shot});
    // 交互状态 · hover, focus and the mobile drawer are part of the design, so they get captured too
    if (arg('states', '') === 'on') {
      const nav = tab.locator('.nav-item').nth(2);
      if (await nav.count()) { await nav.hover(); await tab.screenshot({path: join(outDir, `${page}.${theme}.navhover.png`)}); }
      const row = tab.locator('tbody tr, .record-row, .file-row, .stage-card').first();
      if (await row.count()) { await row.hover(); await tab.screenshot({path: join(outDir, `${page}.${theme}.rowhover.png`)}); }
      const field = tab.locator('input, select, textarea').first();
      if (await field.count()) { await field.focus(); await tab.screenshot({path: join(outDir, `${page}.${theme}.focus.png`)}); }
    }
    if (width <= 700) {
      const menu = tab.locator('.mobile-menu');
      if (await menu.count()) { await menu.click(); await tab.waitForTimeout(250); await tab.screenshot({path: join(outDir, `${page}.${theme}.drawer.png`)}); }
    }
    const report = await tab.evaluate(() => ({
      stub: typeof window.__SHOT + '/' + typeof window.__TAURI__,
      attr: document.documentElement.getAttribute('data-theme') + '/' + localStorage.getItem('haopaper-theme'),
      errors: [...document.querySelectorAll('.alert.error')].map(e => e.textContent.trim().slice(0, 200)),
      empty: [...document.querySelectorAll('.empty-state p')].map(e => e.textContent.trim().slice(0, 80)),
      log: (window.__SHOT?.log ?? []).filter((v, i, a) => a.indexOf(v) === i),
    }));
    results.push({page, theme, stub: report.stub, attr: report.attr, file: shot.split(sep).slice(-2).join('/'), errors: report.errors, empty: report.empty.length, problems: [...new Set(problems)]});
    if (report.log.length) console.log(`  unhandled commands on ${page}/${theme}: ${report.log.join(', ')}`);
    await tab.close();
  }
  await context.close();
}
await browser.close();
server.close(); server.closeAllConnections();
const file = join(outDir, 'report.json');
writeFileSync(file, JSON.stringify(results, null, 2));
for (const r of results) {
  const bad = [...r.errors, ...r.problems];
  console.log(`${bad.length ? '!!' : 'ok'} ${r.file}${bad.length ? ' — ' + bad.join(' | ') : ''}${r.empty ? ` (empty states: ${r.empty})` : ''}`);
}
console.log(`saved ${results.length} shots to ${outDir}`);
