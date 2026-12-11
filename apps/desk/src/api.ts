import {
  invokeNative,
  isTauriRuntime,
  localGet,
  localSet,
  rpc,
  subscribeFileDrop,
  subscribeUpdates,
} from './lib/api/client';
import type {
  CommandReceipt,
  HubSearchResponse,
  ModelProvider,
  ModelRoute,
  Project,
  RunMode,
  ServiceConfig,
  Settings,
  Stage,
} from './lib/types';

export {
  invokeNative,
  isTauriRuntime,
  localGet,
  localSet,
  rpc,
  subscribeFileDrop,
  subscribeUpdates,
};
export type { CommandReceipt, HubSearchResponse, ModelProvider, ModelRoute, Project, Settings };

export type DeskProtocol = 'openai' | 'anthropic';
export type ParsingKind = 'oxr' | 'mineru';

export interface ModelForm {
  protocol: DeskProtocol;
  baseUrl: string;
  model: string;
  apiKey: string;
  credentialRef: string;
}

export interface ParsingForm {
  kind: ParsingKind;
  baseUrl: string;
  token: string;
  credentialRef: string;
}

export interface DebateForm {
  available: string[];
  skeptic: string;
  judge: string;
}

export interface ConfigForm extends ModelForm {
  parsing: ParsingForm;
  debate: DebateForm;
  runModeForNewProject: RunMode;
}

export interface DebateSaveState {
  available: string[];
  skeptic: string | null;
  judge: string | null;
}

export interface SavedModelConfig {
  settings: Settings;
  debate: DebateSaveState;
}

export const PROVIDER_ID = 'desk-model';
const ROUTE_ID = 'desk-default';
const SECRET_REF = 'desk-model-key';
export const DEBATE_ROLES = ['proposer', 'lead_skeptic', 'judge'] as const;

// 新装研究台的默认模型连接：本机 Magpie 的 OpenAI 兼容端点与其默认模型。
// 仅在没有任何 provider 时作为空表单的预填值；mock 模式自带 provider，不受影响。
const DEFAULT_MODEL = {
  baseUrl: 'http://127.0.0.1:3425/v1',
  model: 'auto/gpt-6.2-sol',
} as const;

export function resolveDebateModels(
  available: string[],
  chosen: string,
  preferred: { skeptic?: string; judge?: string } = {},
): [string, string] | null {
  const unique = Array.from(new Set(available.map((id) => id.trim()).filter(Boolean)));
  const pickable = unique.filter((id) => id !== chosen);
  const base = (id: string) => id.split('/').pop()!.split(':')[0].toLowerCase();
  const family = base(chosen);
  // 优先挑名字家族不同的模型，避免同一底座的别名互相辩论。
  const candidates = [...pickable].sort(
    (a, b) => Number(base(a) === family) - Number(base(b) === family),
  );
  const valid = (id?: string) => (id && pickable.includes(id) ? id : null);
  let skeptic = valid(preferred.skeptic);
  let judge = valid(preferred.judge);
  if (skeptic && judge === skeptic) judge = null;
  const remaining = candidates.filter((id) => id !== skeptic && id !== judge);
  if (!skeptic) skeptic = remaining.shift() ?? null;
  if (!judge) judge = candidates.find((id) => id !== skeptic && id !== judge) ?? null;
  if (!skeptic || !judge) return null;
  return [skeptic, judge];
}

export async function discoverModels(providerId = PROVIDER_ID): Promise<string[]> {
  const models = await rpc<string[]>('discover_models', { provider_id: providerId });
  return Array.isArray(models) ? models : [];
}

export function isModelConfigured(settings: Settings | null): boolean {
  if (!settings) return false;
  const defaultRoute = settings.routes.find(
    (route) => !route.project_id && !route.stage && !route.role,
  );
  if (!defaultRoute) return false;
  const provider = settings.providers.find(
    (item) => item.id === defaultRoute.primary.provider_id && item.enabled,
  );
  return Boolean(
    provider?.models.some((model) => model.id === defaultRoute.primary.model),
  );
}

export interface DefaultModelAlert {
  name: string;
  reason: string;
}

export function defaultModelRef(
  settings: Settings | null,
): { providerId: string; model: string } | null {
  const route = settings?.routes.find(
    (item) => !item.project_id && !item.stage && !item.role,
  );
  if (!route?.primary?.model) return null;
  return { providerId: route.primary.provider_id, model: route.primary.model };
}

// 启动后的后台自检：默认模型是否真的还能用。返回 null 表示可用，否则给出简短原因。
// 不阻塞首屏、不自动切换模型，只用于提示。
export async function checkDefaultModel(
  settings: Settings | null,
): Promise<DefaultModelAlert | null> {
  const ref = defaultModelRef(settings);
  if (!ref) return null;
  let live: string[] = [];
  try {
    live = await discoverModels(ref.providerId);
  } catch (reason) {
    return { name: ref.model, reason: resolveErrorMessage(reason) || '无法连接模型服务' };
  }
  if (live.length > 0 && !live.includes(ref.model)) {
    return { name: ref.model, reason: 'Magpie 当前没有这个模型' };
  }
  try {
    await rpc('test_model', { model: { provider_id: ref.providerId, model: ref.model } });
  } catch (reason) {
    return { name: ref.model, reason: resolveErrorMessage(reason) || '连接测试没有通过' };
  }
  return null;
}

export function formFromSettings(settings: Settings | null): ConfigForm {
  const provider =
    settings?.providers.find((item) => item.id === PROVIDER_ID) ??
    settings?.providers.find((item) => item.enabled && item.models.length > 0) ??
    null;
  const service =
    settings?.services.find((item) => item.id === 'desk-pdf') ??
    settings?.services.find((item) => item.kind === 'oxr') ??
    settings?.services.find((item) => item.kind === 'mineru') ??
    null;
  const debateRoute = (role: string) =>
    settings?.routes.find(
      (route) =>
        route.project_id == null && route.stage === 'MODEL_DEBATE' && route.role === role,
    );
  return {
    protocol: provider?.protocol === 'anthropic_messages' ? 'anthropic' : 'openai',
    baseUrl: provider?.base_url ?? DEFAULT_MODEL.baseUrl,
    model: provider?.models[0]?.id ?? DEFAULT_MODEL.model,
    apiKey: '',
    credentialRef: provider?.credential_ref || SECRET_REF,
    parsing: {
      kind: service?.kind === 'mineru' ? 'mineru' : 'oxr',
      baseUrl: service?.base_url ?? '',
      token: '',
      credentialRef: service?.credential_ref || 'desk-pdf-token',
    },
    debate: {
      available: provider?.models.map((model) => model.id) ?? [],
      skeptic: debateRoute('lead_skeptic')?.primary.model ?? '',
      judge: debateRoute('judge')?.primary.model ?? '',
    },
    runModeForNewProject: settings?.run_mode_for_new_project ?? 'fast',
  };
}

function buildProvider(
  form: ModelForm,
  revision: number,
  extraModels: string[] = [],
  credentialRef: string | null = form.credentialRef || SECRET_REF,
): ModelProvider {
  const anthropic = form.protocol === 'anthropic';
  const modelIds = Array.from(
    new Set([form.model.trim(), ...extraModels.map((id) => id.trim())].filter(Boolean)),
  );
  return {
    id: PROVIDER_ID,
    name: '研究台模型',
    revision,
    enabled: true,
    protocol: anthropic ? 'anthropic_messages' : 'openai_chat_completions',
    base_url: form.baseUrl.trim().replace(/\/+$/, ''),
    endpoint: null,
    credential_ref: credentialRef,
    auth_header: null,
    extra_headers: {},
    secret_headers: {},
    models: modelIds.map((id) => ({
      id,
      identity: id,
      aliases: [],
      capabilities: ['chat', 'stream'],
      capability_checks: {},
      context_limit: null,
      parameters: {},
    })),
    models_endpoint: null,
    anthropic_version: anthropic ? '2023-06-01' : null,
  };
}

function buildRoute(
  id: string,
  form: ModelForm,
  provider: ModelProvider,
  revision: number,
  scope: { stage?: Stage; role?: string } = {},
  model: string = form.model.trim(),
): ModelRoute {
  return {
    id,
    revision,
    project_id: null,
    stage: scope.stage ?? null,
    role: scope.role ?? null,
    primary: { provider_id: provider.id, model },
    fallbacks: [],
    required_capabilities: ['chat'],
    system_prompt: '',
    parameters: {},
  };
}

function isDebateRoleRoute(route: ModelRoute): boolean {
  return (
    route.project_id == null &&
    route.stage === 'MODEL_DEBATE' &&
    route.role != null &&
    (DEBATE_ROLES as readonly string[]).includes(route.role)
  );
}

const REVIEWER_STAGES: Stage[] = [
  'THEORY_VERIFICATION',
  'SIMULATION_REVIEW',
  'FINAL_VALIDATION',
];

function isReviewerRoute(route: ModelRoute): boolean {
  return (
    route.project_id == null &&
    route.role == null &&
    route.stage != null &&
    REVIEWER_STAGES.includes(route.stage)
  );
}

function mergeService(settings: Settings, parsing: ParsingForm): ServiceConfig[] {
  const base = settings.services.filter(
    (service) => service.id !== 'desk-pdf' && service.kind !== parsing.kind,
  );
  if (!parsing.baseUrl.trim()) return base;
  return [
    ...base,
    {
      id: 'desk-pdf',
      kind: parsing.kind,
      name: parsing.kind === 'oxr' ? 'PDF 解析服务 · OXR' : 'PDF 解析服务 · MinerU',
      base_url: parsing.baseUrl.trim().replace(/\/+$/, ''),
      credential_ref: parsing.credentialRef || 'desk-pdf-token',
      enabled: true,
      options: {},
    },
  ];
}

export async function saveModelConfig(
  form: ConfigForm,
  includeParsing = true,
): Promise<SavedModelConfig> {
  const existing = await rpc<Settings>('read_settings');
  const revision = existing.revision;
  // 本地服务常常不需要密钥；没有实际密钥时不能留下悬空的凭据引用，否则读取模型列表会失败。
  const credentialRef = form.credentialRef || SECRET_REF;
  const boundCredentialRef =
    form.apiKey.trim() || (await secretConfigured(credentialRef)) ? credentialRef : null;
  const provider = buildProvider(
    form,
    revision,
    [form.debate.skeptic, form.debate.judge],
    boundCredentialRef,
  );
  const route = buildRoute(ROUTE_ID, form, provider, revision);
  // 旧提出者路由引用的是上一个模型，先换成本次选择的模型，避免第一次保存校验失败。
  const proposerRoute = buildRoute(`desk-debate-proposer`, form, provider, revision, {
    stage: 'MODEL_DEBATE',
    role: 'proposer',
  });
  const providers = [provider, ...existing.providers.filter((item) => item.id !== PROVIDER_ID)];
  // 全局默认路由的作用域是全 null，保留任意一条都会与桌面路由撞作用域（后端 duplicate_route）。
  const routes = [
    route,
    proposerRoute,
    ...existing.routes.filter(
      (item) =>
        item.id !== ROUTE_ID &&
        !(item.project_id == null && item.stage === 'MODEL_DEBATE' && item.role === 'proposer') &&
        (item.project_id != null || item.stage != null || item.role != null),
    ),
  ];
  const next: Settings = {
    ...existing,
    providers,
    routes,
    services: includeParsing ? mergeService(existing, form.parsing) : existing.services,
    run_mode_for_new_project: form.runModeForNewProject,
  };
  let saved = await rpc<Settings>('save_settings', { settings: next });
  if (form.apiKey.trim()) {
    await rpc('save_secret', {
      reference: form.credentialRef || SECRET_REF,
      secret: form.apiKey.trim(),
    });
  }
  if (includeParsing && form.parsing.token.trim() && form.parsing.baseUrl.trim()) {
    await rpc('save_secret', {
      reference: form.parsing.credentialRef || 'desk-pdf-token',
      secret: form.parsing.token.trim(),
    });
  }

  // 找方向阶段要求提出者、主反方、裁决者三个不同模型；保存服务后再读取它的模型列表。
  let available: string[] = [];
  try {
    available = await discoverModels(PROVIDER_ID);
  } catch {
    available = [];
  }
  const picks = resolveDebateModels(available, form.model.trim(), {
    skeptic: form.debate.skeptic,
    judge: form.debate.judge,
  });
  if (picks) {
    const debateProvider = buildProvider(form, saved.revision, picks, boundCredentialRef);
    saved = await rpc<Settings>('save_settings', {
      settings: {
        ...saved,
        providers: [
          debateProvider,
          ...saved.providers.filter((item) => item.id !== PROVIDER_ID),
        ],
        routes: [
          buildRoute(`desk-debate-proposer`, form, debateProvider, saved.revision, {
            stage: 'MODEL_DEBATE',
            role: 'proposer',
          }),
          buildRoute(
            `desk-debate-lead_skeptic`,
            form,
            debateProvider,
            saved.revision,
            { stage: 'MODEL_DEBATE', role: 'lead_skeptic' },
            picks[0],
          ),
          buildRoute(
            `desk-debate-judge`,
            form,
            debateProvider,
            saved.revision,
            { stage: 'MODEL_DEBATE', role: 'judge' },
            picks[1],
          ),
          // 独立审查阶段必须避开被审对象的生成模型，否则后端会拒绝重复身份。
          buildRoute(
            'desk-review-theory',
            form,
            debateProvider,
            saved.revision,
            { stage: 'THEORY_VERIFICATION' },
            picks[1],
          ),
          buildRoute(
            'desk-review-simulation',
            form,
            debateProvider,
            saved.revision,
            { stage: 'SIMULATION_REVIEW' },
            picks[1],
          ),
          buildRoute(
            'desk-review-final',
            form,
            debateProvider,
            saved.revision,
            { stage: 'FINAL_VALIDATION' },
            picks[0],
          ),
          ...saved.routes.filter((item) => !isDebateRoleRoute(item) && !isReviewerRoute(item)),
        ],
      },
    });
  }
  return {
    settings: saved,
    debate: { available, skeptic: picks?.[0] ?? null, judge: picks?.[1] ?? null },
  };
}

export async function testModelConnection(form: ModelForm): Promise<string> {
  const result = await rpc<{ actual_model?: string; duration_ms?: number }>('test_model', {
    model: { provider_id: PROVIDER_ID, model: form.model.trim() },
  });
  const name = result?.actual_model || form.model.trim();
  const duration = result?.duration_ms ? ` · ${Math.round(result.duration_ms)} ms` : '';
  return `${name} 连接正常${duration}`;
}

export async function secretConfigured(reference: string): Promise<boolean> {
  try {
    const result = await rpc<{ configured?: boolean }>('secret_status', { reference });
    return Boolean(result?.configured);
  } catch {
    return false;
  }
}

export async function testPdfService(baseUrl?: string): Promise<string> {
  const result = await rpc<{ ok?: boolean; base_url?: string; health?: { model_ready?: boolean } }>(
    'test_oxr_service',
    { base_url: baseUrl?.trim() || null },
  );
  if (!result?.ok) return '解析服务已连接，但模型尚未就绪。';
  return `${result.base_url || baseUrl || 'PDF 解析服务'} 连接正常`;
}

export function resolveErrorMessage(error: unknown): string {
  return error instanceof Error ? error.message : String((error as any)?.message ?? error ?? '');
}

export function isDesktop(): boolean {
  return isTauriRuntime();
}
