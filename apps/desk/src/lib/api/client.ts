import {
  CONTRACT_VERSION,
  type CommandReceipt,
  type PivotDecision,
  type ProjectSnapshot,
  type ResearchBranch,
  type ResearchRecord,
  type RunMode,
  type Settings,
} from '../types';
import {
  MOCK_ACTIONS,
  MOCK_ANNOTATIONS,
  MOCK_BACKUPS,
  MOCK_BROWSER_STATUS,
  MOCK_HUB_ENV,
  MOCK_HUB_PAPERS,
  MOCK_HUB_SEARCH,
  MOCK_JOURNAL_METRICS,
  MOCK_ONLINE_READ,
  MOCK_PAPER_META,
  MOCK_POLICIES,
  MOCK_SETTINGS,
  MOCK_SNAPSHOT,
  MOCK_WORKSPACE,
} from './mockData';

declare global {
  interface Window {
    __TAURI__?: {
      core: {
        invoke: <T = any>(cmd: string, args?: Record<string, any>) => Promise<T>;
      };
      event: {
        listen: (
          event: string,
          handler: (event: { payload: any }) => void,
        ) => Promise<(() => void) | { unlisten: () => void }>;
      };
    };
  }
}

export function isTauriRuntime(): boolean {
  return typeof window !== 'undefined' && Boolean(window.__TAURI__?.core?.invoke);
}

export function newId(): string {
  if (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function') {
    return crypto.randomUUID();
  }
  return 'id-' + Math.random().toString(36).slice(2) + '-' + Date.now().toString(36);
}

export function localGet(key: string): string | null {
  try {
    return window.localStorage.getItem(key);
  } catch {
    return null;
  }
}

export function localSet(key: string, value: string): void {
  try {
    window.localStorage.setItem(key, value);
  } catch {
    // ignore storage quota errors
  }
}

export async function copyToClipboard(text: string): Promise<void> {
  if (navigator.clipboard?.writeText) {
    await navigator.clipboard.writeText(text);
    return;
  }
  const ta = document.createElement('textarea');
  ta.value = text;
  ta.style.position = 'fixed';
  ta.style.opacity = '0';
  document.body.appendChild(ta);
  ta.select();
  const ok = document.execCommand('copy');
  ta.remove();
  if (!ok) throw new Error('剪贴板写入失败');
}

/* Stateful in-memory preview mirror for standalone browser QA / preview */
const previewState = {
  workspace: structuredClone(MOCK_WORKSPACE),
  snapshot: structuredClone(MOCK_SNAPSHOT),
  settings: structuredClone(MOCK_SETTINGS),
  paperMeta: structuredClone(MOCK_PAPER_META),
  annotations: structuredClone(MOCK_ANNOTATIONS),
  policies: structuredClone(MOCK_POLICIES),
  backups: structuredClone(MOCK_BACKUPS),
  listeners: new Set<(payload: any) => void>(),
};

function emitPreview(payload: any) {
  previewState.workspace.last_event += 1;
  previewState.snapshot.last_event = previewState.workspace.last_event;
  previewState.listeners.forEach((cb) => cb(payload));
}

function buildPreviewExport(kind: string): { content: string; filename: string; count: number } {
  const papers = previewState.snapshot.records.filter((r) => r.kind === 'prior_work');
  const notes = previewState.snapshot.records.filter((r) => r.kind === 'reading_note');
  const ideas = previewState.snapshot.records.filter((r) => r.kind === 'candidate_idea');
  if (kind === 'bibtex') {
    const content = papers
      .map((p, idx) => {
        const b = p.body;
        const authors = Array.isArray(b.authors) ? b.authors.join(' and ') : '';
        return `@article{ref${b.year || 2024}_${idx + 1},\n  title = {{${b.title || p.title}}},\n  author = {${authors}},\n  journal = {${b.journal || ''}},\n  year = {${b.year || ''}},\n  doi = {${b.doi || ''}}\n}`;
      })
      .join('\n\n');
    return { content, filename: 'references.bib', count: papers.length };
  }
  if (kind === 'matrix') {
    const rows = papers
      .map(
        (p) =>
          `| ${p.title} | ${p.body.year || '—'} | ${p.body.problem || '—'} | ${p.body.method_tradeoff || '—'} | ${p.body.limitations || '—'} | ${p.body.baseline || '—'} |`,
      )
      .join('\n');
    const content = `# 文献横向对比矩阵 · ${previewState.snapshot.project.title}\n\n| 文献 | 年份 | 核心问题 | 方法取舍 | 隐含假设与局限 | 最强基线 |\n| --- | --- | --- | --- | --- | --- |\n${rows}`;
    return { content, filename: 'literature-matrix.md', count: papers.length };
  }
  if (kind === 'notes') {
    const content = `# 精读批注与摘录汇编\n\n${notes
      .map((n) => `## ${n.title}\n\n> ${n.body.quote || ''}\n\n${n.body.note || ''}`)
      .join('\n\n')}`;
    return { content, filename: 'reading-notes.md', count: notes.length };
  }
  const content = `# 完整科研工作简报 · ${previewState.snapshot.project.title}\n\n## 研究目标\n${previewState.snapshot.project.brief}\n\n## 候选研究方向 (${ideas.length})\n${ideas
    .map(
      (i) =>
        `### ${i.title}\n- 推荐档位：${i.body.assessment?.recommendation_tier || '—'}\n- 核心新机制：${i.body.idea?.new_mechanism || '—'}\n- 最强基线：${i.body.idea?.strongest_baseline || '—'}`,
    )
    .join('\n\n')}`;
  return { content, filename: 'research-dossier.md', count: papers.length + ideas.length };
}

async function mockInvoke<T>(name: string, args: Record<string, any> = {}): Promise<T> {
  if (name === 'dispatch') {
    const cmd = args.envelope?.command;
    const type: string = cmd?.type;
    const payload = cmd?.payload ?? {};
    switch (type) {
      case 'workspace':
        return structuredClone(previewState.workspace) as T;
      case 'project':
        return structuredClone(previewState.snapshot) as T;
      case 'project_actions':
        return structuredClone(MOCK_ACTIONS) as T;
      case 'read_settings':
        return structuredClone(previewState.settings) as T;
      case 'save_settings':
        previewState.settings = structuredClone(payload.settings);
        return structuredClone(previewState.settings) as T;
      case 'discover_models': {
        // ?mock-stale-model=1 让默认模型 gpt-5 从列表消失，用于演练“模型缺失”横幅。
        const stale =
          typeof window !== 'undefined' &&
          new URLSearchParams(window.location.search).get('mock-stale-model') === '1';
        const models = ['gpt-5', 'claude-sonnet', 'deepseek-r1', 'gemini-2.5-pro'];
        return (stale ? models.filter((id) => id !== 'gpt-5') : models) as T;
      }
      case 'paper_meta_list':        return structuredClone(previewState.paperMeta) as T;
      case 'paper_meta_set': {
        const idx = previewState.paperMeta.findIndex((m) => m.paper_id === payload.paper_id);
        const next = {
          paper_id: payload.paper_id,
          tags: payload.tags,
          favorite: payload.favorite,
          is_read: payload.is_read,
        };
        if (idx >= 0) previewState.paperMeta[idx] = next;
        else previewState.paperMeta.push(next);
        return structuredClone(next) as T;
      }
      case 'annotation_list':
        return previewState.annotations.filter((a) => a.paper_id === payload.paper_id && !a.deleted) as T;
      case 'annotation_add': {
        const ann = {
          id: newId(),
          paper_id: payload.paper_id,
          page: payload.page,
          rect: payload.rect,
          quote: payload.quote,
          text: payload.text,
          color: payload.color,
          created_at: new Date().toISOString(),
        };
        previewState.annotations.unshift(ann);
        emitPreview({ type: 'state_changed' });
        return ann as T;
      }
      case 'annotation_delete': {
        const target = previewState.annotations.find((a) => a.id === payload.annotation_id);
        if (target) target.deleted = true;
        return { deleted: true } as T;
      }
      case 'records': {
        const kind = payload.kind;
        const q = String(payload.query || '').toLowerCase();
        const filtered = previewState.snapshot.records.filter(
          (r) =>
            (!kind || r.kind === kind) &&
            (!q || r.title.toLowerCase().includes(q) || JSON.stringify(r.body).toLowerCase().includes(q)),
        );
        const offset = payload.offset || 0;
        const limit = payload.limit || 50;
        return {
          items: structuredClone(filtered.slice(offset, offset + limit)),
          total: filtered.length,
          offset,
          limit,
        } as T;
      }
      case 'record': {
        const found = previewState.snapshot.records.find((r) => r.id === payload.reference?.id);
        if (!found) throw new Error('未找到对应的研究记录');
        return structuredClone(found) as T;
      }
      case 'save_workflow_card': {
        const existingIdx = payload.record_id
          ? previewState.snapshot.records.findIndex((r) => r.id === payload.record_id)
          : -1;
        const next: ResearchRecord = {
          id: payload.record_id || newId(),
          project_id: payload.project_id,
          run_id: previewState.snapshot.run.id,
          revision: existingIdx >= 0 ? previewState.snapshot.records[existingIdx].revision + 1 : 1,
          research_revision: previewState.snapshot.project.revision,
          kind: payload.kind,
          title: payload.title,
          body: payload.body,
          evidence_kind: payload.kind === 'candidate_idea' ? 'hypothesis' : 'literature',
          applicability: 'current',
          source_refs: payload.source_refs || [],
          created_at: new Date().toISOString(),
        };
        if (existingIdx >= 0) previewState.snapshot.records[existingIdx] = next;
        else previewState.snapshot.records.unshift(next);
        emitPreview({ type: 'state_changed' });
        return structuredClone(next) as T;
      }
      case 'workflow_export': {
        const exp = buildPreviewExport(payload.kind);
        return { ...exp, path: payload.write_file ? `exports/${exp.filename}` : null } as T;
      }
      case 'control_run': {
        if (payload.action === 'pause') previewState.snapshot.run.status = 'PAUSED';
        else if (payload.action === 'resume' || payload.action === 'start')
          previewState.snapshot.run.status = 'RUNNING';
        else if (payload.action === 'cancel') previewState.snapshot.run.status = 'CANCELLED';
        emitPreview({ type: 'state_changed' });
        return {
          request_id: args.envelope.request_id,
          state: 'accepted',
          message: `研究运行状态已更新为 ${previewState.snapshot.run.status}`,
        } as T;
      }
      case 'send_message': {
        const userMsg = {
          id: newId(),
          project_id: payload.project_id,
          run_id: previewState.snapshot.run.id,
          role: 'user',
          content: payload.content,
          stage: payload.stage ?? previewState.snapshot.run.stage,
          attachments: payload.attachments || [],
          state: 'completed',
          created_at: new Date().toISOString(),
        };
        previewState.snapshot.messages.push(userMsg);
        emitPreview({ type: 'state_changed' });
        setTimeout(() => {
          const replyText = `已结合当前项目证据链分析你的问题：\n\n- 已关联文献与仿真数据（修订 ${previewState.snapshot.project.revision}）\n- 在真实桌面端运行并配置模型密钥后，此处会流式输出你的模型实时推理结果，并附带可点击的 \`haopaper://record/\` 溯源锚点。`;
          previewState.snapshot.messages.push({
            id: newId(),
            project_id: payload.project_id,
            run_id: previewState.snapshot.run.id,
            role: 'assistant',
            content: replyText,
            stage: previewState.snapshot.run.stage,
            attachments: [],
            state: 'completed',
            created_at: new Date().toISOString(),
          });
          emitPreview({ type: 'task_finished', project_id: payload.project_id, task_kind: 'chat' });
        }, 350);
        return { request_id: args.envelope.request_id, state: 'queued', message: '消息已发送' } as T;
      }
      case 'create_project': {
        const proj = {
          id: newId(),
          title: payload.title,
          brief: payload.brief,
          revision: 1,
          created_at: new Date().toISOString(),
          updated_at: new Date().toISOString(),
          archived: false,
          active_run_id: newId(),
          run_mode: payload.run_mode ?? 'fast',
        };
        previewState.workspace.projects.unshift(proj);
        previewState.snapshot.project = proj;
        emitPreview({ type: 'state_changed' });
        return proj as T;
      }
      case 'revise_brief': {
        previewState.snapshot.project.brief = payload.brief;
        previewState.snapshot.project.revision += 1;
        emitPreview({ type: 'state_changed' });
        return structuredClone(previewState.snapshot.project) as T;
      }
      case 'resolve_pivot': {
        const d = previewState.snapshot.pivot_decisions.find((x) => x.id === payload.decision_id);
        if (d) {
          d.status = payload.approve ? 'approved' : 'rejected';
          d.choice = d.status;
          d.decided_at = new Date().toISOString();
        }
        emitPreview({ type: 'state_changed' });
        return structuredClone(d ?? {}) as T;
      }
      case 'create_branch': {
        const b: ResearchBranch = {
          id: newId(),
          project_id: payload.project_id,
          run_id: previewState.snapshot.run.id,
          parent_id: payload.parent_id || null,
          title: payload.title,
          hypothesis: payload.hypothesis,
          falsifier: payload.falsifier,
          status: 'proposed',
          research_revision: previewState.snapshot.project.revision,
          evidence_refs: [],
          created_at: new Date().toISOString(),
          updated_at: new Date().toISOString(),
        };
        previewState.snapshot.branches.push(b);
        emitPreview({ type: 'state_changed' });
        return b as T;
      }
      case 'request_pivot': {
        const p: PivotDecision = {
          id: newId(),
          project_id: payload.project_id,
          kind: payload.kind,
          target_id: payload.target_id || null,
          choice: 'pending',
          reason: payload.reason,
          status: 'pending',
          actor: 'researcher',
          created_at: new Date().toISOString(),
          decided_at: null,
        };
        previewState.snapshot.pivot_decisions.unshift(p);
        emitPreview({ type: 'state_changed' });
        return p as T;
      }
      case 'backups':
        return structuredClone(previewState.backups) as T;
      case 'recovery_state':
        return null as T;
      case 'recovery_preflight':
        return { ready: true, checks: [], message: '恢复预检通过' } as T;
      case 'reconcile_external_unknown':
        return { request_id: args.envelope.request_id, state: 'accepted', message: '已核对该条外部任务回执，继续时重新执行' } as T;
      case 'policies':
        return structuredClone(previewState.policies) as T;
      case 'policy_evaluation_status':
        return { state: 'idle', progress: 0, message: null } as T;
      case 'browser_status':
        return structuredClone(MOCK_BROWSER_STATUS) as T;
      case 'literature_repair_queue':
        return { failures: [], source_pdfs: previewState.snapshot.artifacts.filter((a) => a.kind === 'source_pdf') } as T;
      case 'propose_directions':
        return { request_id: args.envelope.request_id, state: 'queued', message: '已加入研究方向分析队列' } as T;
      case 'export_project':
        return { request_id: args.envelope.request_id, state: 'queued', message: '正式科研资料包导出已受理' } as T;
      case 'review_evidence':
        return { invalidated_count: 0 } as T;
      case 'translate_text':
        return {
          translation: `【预览翻译】${payload.text}`,
          model: 'preview-translator',
          route: 'default',
        } as T;
      case 'test_oxr_service':
        return {
          ok: true,
          base_url: payload.base_url || 'https://oxr.example.com',
          token_source: 'preview',
          health: { api: true, layout: true, model_ready: true },
        } as T;
      case 'proxy_test':
        return {
          ok: true,
          status: 204,
          elapsed_ms: 42,
          proxy: `http://${payload.host}:${payload.port}`,
        } as T;
      case 'probe_host_key':
        return {
          target_id: payload.target_id,
          public_key: 'ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIPreviewHostKeyDemo',
          trusted: false,
        } as T;
      case 'tag_rename': {
        let renamed = 0;
        previewState.paperMeta.forEach((m) => {
          if (m.tags.includes(payload.from)) {
            m.tags = Array.from(new Set(m.tags.map((t) => (t === payload.from ? payload.to : t))));
            renamed += 1;
          }
        });
        return { renamed } as T;
      }
      default:
        return { request_id: args.envelope?.request_id ?? newId(), state: 'ok', message: '操作已完成' } as T;
    }
  }

  switch (name) {
    case 'paper_hub_env':
      return structuredClone(MOCK_HUB_ENV) as T;
    case 'paper_hub_search':
      return structuredClone(MOCK_HUB_SEARCH) as T;
    case 'paper_hub_journal_metrics':
      return structuredClone(MOCK_JOURNAL_METRICS) as T;
    case 'paper_hub_relations':
      return structuredClone(MOCK_HUB_PAPERS) as T;
    case 'paper_hub_read_online':
      return structuredClone(MOCK_ONLINE_READ) as T;
    case 'paper_hub_download':
      return {
        status: 'downloaded',
        filename: 'downloaded-paper.pdf',
        bytes: 1_842_000,
        via: 'arxiv_pdf',
        artifact_id: 'art-pdf-1',
      } as T;
    case 'paper_hub_open_url':
      window.open(args.url, '_blank', 'noopener');
      return 'system-browser' as T;
    case 'pick_papers':
    case 'pick_markdown':
      return [] as T;
    default:
      return null as T;
  }
}

export async function invokeNative<T = any>(name: string, args: Record<string, any> = {}): Promise<T> {
  if (!isTauriRuntime()) {
    return mockInvoke<T>(name, args);
  }
  try {
    return await window.__TAURI__!.core.invoke<T>(name, args);
  } catch (err: any) {
    if (err && typeof err === 'object' && typeof err.message === 'string') {
      throw new Error(err.message);
    }
    throw new Error(typeof err === 'string' ? err : err?.toString?.() ?? '后台调用失败');
  }
}

export async function rpc<T = any>(
  type: string,
  payload?: Record<string, any>,
  requestId?: string,
): Promise<T> {
  const command = payload === undefined ? { type } : { type, payload };
  const envelope = {
    version: CONTRACT_VERSION,
    request_id: requestId ?? newId(),
    command,
  };
  return invokeNative<T>('dispatch', { envelope });
}

export async function subscribeUpdates(callback: (payload: any) => void): Promise<() => void> {
  if (!isTauriRuntime()) {
    previewState.listeners.add(callback);
    return () => {
      previewState.listeners.delete(callback);
    };
  }
  const un = await window.__TAURI__!.event.listen('research-update', (event) => {
    callback(event.payload);
  });
  return () => {
    if (typeof un === 'function') un();
    else if (un && typeof un.unlisten === 'function') un.unlisten();
  };
}

export async function subscribeFileDrop(callback: (paths: string[]) => void): Promise<() => void> {
  if (!isTauriRuntime()) return () => {};
  try {
    const un = await window.__TAURI__!.event.listen('tauri://drag-drop', (event) => {
      const paths = event?.payload?.paths;
      if (Array.isArray(paths) && paths.length > 0) {
        callback(paths);
      }
    });
    return () => {
      if (typeof un === 'function') un();
      else if (un && typeof un.unlisten === 'function') un.unlisten();
    };
  } catch {
    return () => {};
  }
}

export type { CommandReceipt, ProjectSnapshot, Settings };
