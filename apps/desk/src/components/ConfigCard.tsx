import React, { useEffect, useMemo, useRef, useState } from 'react';
import {
  ArrowLeft,
  ArrowRight,
  Cable,
  Check,
  ChevronDown,
  Eye,
  EyeOff,
  Loader2,
  LockKeyhole,
  RefreshCw,
  X,
} from 'lucide-react';
import {
  formFromSettings,
  localGet,
  localSet,
  saveModelConfig,
  secretConfigured,
  testModelConnection,
  resolveErrorMessage,
  discoverModels,
  resolveDebateModels,
  PROVIDER_ID,
  type ConfigForm,
  type Settings,
} from '../api';
import {
  RUN_MODE_ASK_KEY,
  RUN_MODE_LABELS,
  RUN_MODE_TIMES,
  type RunMode,
} from '../lib/types';
import { Wordmark } from './Wordmark';

interface ConfigCardProps {
  initial: Settings | null;
  firstRun: boolean;
  onSaved: (settings: Settings) => void;
  onPersisted?: (settings: Settings) => void;
  onClose?: () => void;
}

type TestState =
  | { state: 'idle' }
  | { state: 'testing' }
  | { state: 'ok'; message: string }
  | { state: 'error'; message: string };

function validate(form: ConfigForm): string | null {
  if (!form.baseUrl.trim()) return '请填写模型服务地址。';
  try {
    const parsed = new URL(form.baseUrl.trim());
    if (!['http:', 'https:'].includes(parsed.protocol)) return '服务地址需要以 http:// 或 https:// 开头。';
  } catch {
    return '服务地址看起来不完整，请填写完整的 http(s) 地址。';
  }
  if (!form.model.trim()) return '请填写模型名称。';
  if (form.parsing.baseUrl.trim()) {
    try {
      const parsed = new URL(form.parsing.baseUrl.trim());
      if (!['http:', 'https:'].includes(parsed.protocol)) {
        return 'PDF 解析服务地址需要以 http:// 或 https:// 开头。';
      }
    } catch {
      return 'PDF 解析服务地址看起来不完整。';
    }
  }
  return null;
}

export function ConfigCard({
  initial,
  firstRun,
  onSaved,
  onPersisted,
  onClose,
}: ConfigCardProps) {
  const [form, setForm] = useState<ConfigForm>(() => formFromSettings(firstRun ? null : initial));
  const [askBeforeNewRun, setAskBeforeNewRun] = useState<boolean>(
    () => localGet(RUN_MODE_ASK_KEY) !== '0',
  );
  const [modelSaved, setModelSaved] = useState(false);
  const [pdfSaved, setPdfSaved] = useState(false);
  const [showKey, setShowKey] = useState(false);
  const [busy, setBusy] = useState(false);
  const [testState, setTestState] = useState<TestState>({ state: 'idle' });
  const [error, setError] = useState<string | null>(null);
  const [discover, setDiscover] = useState<'idle' | 'loading' | 'ready' | 'error'>('idle');
  // 记录上次成功发现时用的服务地址；地址变了才需要重新落盘并发现。
  const discoveredUrlRef = useRef(form.baseUrl.trim());

  useEffect(() => {
    let active = true;
    Promise.all([
      secretConfigured(form.credentialRef || 'desk-model-key'),
      secretConfigured(form.parsing.credentialRef || 'desk-pdf-token'),
    ]).then(([model, pdf]) => {
      if (!active) return;
      setModelSaved(model);
      setPdfSaved(pdf);
    });
    return () => {
      active = false;
    };
  }, [form.credentialRef, form.parsing.credentialRef]);

  const providerId = useMemo(() => {
    const provider =
      initial?.providers.find((item) => item.id === PROVIDER_ID) ??
      initial?.providers.find((item) => item.enabled && item.models.length > 0);
    return provider?.id ?? PROVIDER_ID;
  }, [initial]);

  const applyLive = (models: string[]) => {
    setForm((current) => {
      const picks = resolveDebateModels(models, current.model, current.debate);
      return {
        ...current,
        debate: {
          available: models,
          skeptic: current.debate.skeptic || picks?.[0] || '',
          judge: current.debate.judge || picks?.[1] || '',
        },
      };
    });
  };

  // 卡片打开即拉取 Magpie 的实时模型列表；只读已保存的 provider，不因为打开就保存设置。
  useEffect(() => {
    let active = true;
    setDiscover('loading');
    discoverModels(providerId)
      .then((models) => {
        if (!active) return;
        applyLive(models);
        discoveredUrlRef.current = form.baseUrl.trim();
        setDiscover('ready');
      })
      .catch(() => {
        if (active) setDiscover('error');
      });
    return () => {
      active = false;
    };
    // 仅在挂载时按已保存的 provider 发现一次。
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [providerId]);

  // 用户改了服务地址或点“刷新”时：discover_models 按 provider_id 读取已保存配置，
  // 所以先用最小保存把当前地址落盘，再按新地址发现。
  const refreshModels = async () => {
    setDiscover('loading');
    try {
      await saveModelConfig(form, false);
      const models = await discoverModels(PROVIDER_ID);
      applyLive(models);
      discoveredUrlRef.current = form.baseUrl.trim();
      setDiscover('ready');
    } catch {
      setDiscover('error');
    }
  };

  const heading = useMemo(
    () =>
      firstRun ? (
        <>
          先让研究台
          <br />
          会思考。
        </>
      ) : (
        '模型与解析'
      ),
    [firstRun],
  );

  const debateOptions = useMemo(() => {
    const ids = new Set(form.debate.available);
    if (form.debate.skeptic) ids.add(form.debate.skeptic);
    if (form.debate.judge) ids.add(form.debate.judge);
    return Array.from(ids);
  }, [form.debate]);

  const debateModelCount = new Set(
    [form.model.trim(), ...form.debate.available].filter(Boolean),
  ).size;
  const debateWarning =
    form.debate.available.length > 0 && debateModelCount < 3
      ? `找方向阶段需要三个不同模型来互相辩论；当前服务只有 ${debateModelCount} 个。`
      : null;

  // 只有真正拿到实时列表后才判断“缺失”，避免把还没发现当成缺失。
  const liveSet = useMemo(() => new Set(form.debate.available), [form.debate.available]);
  const hasLive = discover === 'ready' && form.debate.available.length > 0;
  const missingNote = 'Magpie 当前没有这个模型';
  const modelMissing = hasLive && !!form.model.trim() && !liveSet.has(form.model.trim());
  const skepticMissing = hasLive && !!form.debate.skeptic && !liveSet.has(form.debate.skeptic);
  const judgeMissing = hasLive && !!form.debate.judge && !liveSet.has(form.debate.judge);

  const update = <K extends keyof ConfigForm>(key: K, value: ConfigForm[K]) => {
    setForm((current) => ({ ...current, [key]: value }));
    setTestState({ state: 'idle' });
  };

  const updateParsing = <K extends keyof ConfigForm['parsing']>(
    key: K,
    value: ConfigForm['parsing'][K],
  ) => {
    setForm((current) => ({
      ...current,
      parsing: { ...current.parsing, [key]: value },
    }));
  };

  const updateDebate = (key: 'skeptic' | 'judge', value: string) => {
    setForm((current) => ({
      ...current,
      debate: { ...current.debate, [key]: value },
    }));
  };

  const applyDebateState = (debate: {
    available: string[];
    skeptic: string | null;
    judge: string | null;
  }) => {
    setForm((current) => ({
      ...current,
      debate: {
        available: debate.available.length ? debate.available : current.debate.available,
        skeptic: debate.skeptic ?? current.debate.skeptic,
        judge: debate.judge ?? current.debate.judge,
      },
    }));
  };

  const handleTest = async () => {
    const problem = validate(form);
    if (problem) {
      setError(problem);
      return;
    }
    setError(null);
    setBusy(true);
    setTestState({ state: 'testing' });
    try {
      const { settings: saved, debate } = await saveModelConfig(form);
      applyDebateState(debate);
      onPersisted?.(saved);
      const message = await testModelConnection(form);
      setTestState({ state: 'ok', message });
      setModelSaved(true);
      if (form.parsing.token.trim()) setPdfSaved(true);
    } catch (reason) {
      setTestState({
        state: 'error',
        message: `配置已保存，但连接没有通过：${resolveErrorMessage(reason) || '请检查服务地址、模型名和密钥。'}`,
      });
    } finally {
      setBusy(false);
    }
  };

  const handleSave = async (event: React.FormEvent) => {
    event.preventDefault();
    const problem = validate(form);
    if (problem) {
      setError(problem);
      return;
    }
    setError(null);
    setBusy(true);
    try {
      const { settings: saved, debate } = await saveModelConfig(form);
      applyDebateState(debate);
      if (form.apiKey.trim()) setModelSaved(true);
      if (form.parsing.token.trim()) setPdfSaved(true);
      onSaved(saved);
    } catch (reason) {
      setError(`没有保存成功：${resolveErrorMessage(reason) || '请稍后再试。'}`);
    } finally {
      setBusy(false);
    }
  };

  return (
    <div className={`config-screen${firstRun ? ' config-first' : ''}`}>
      <header className="plain-topbar">
        <Wordmark />
        <div className="topbar-actions">
          {onClose ? (
            <button type="button" className="text-button" onClick={onClose}>
              <ArrowLeft size={15} aria-hidden="true" />
              返回
            </button>
          ) : (
            <span className="topbar-note">本地工作区</span>
          )}
        </div>
      </header>

      <main className="config-stage">
        <section className="config-card" aria-labelledby="config-title">
          <aside className="config-aside">
            <div className="config-aside-mark">
              <Cable size={19} aria-hidden="true" />
            </div>
            <div>
              <h1 id="config-title">{heading}</h1>
              <p className="config-intro">
                {firstRun
                  ? '接上一个你常用的模型，研究台就能读懂材料、提出问题，并在关键节点停下来等你判断。'
                  : '这里决定研究台用哪个模型工作，以及 PDF 由谁解析。改动会用于之后的所有研究。'}
              </p>
            </div>
            <ul className="config-assurances">
              <li>
                <LockKeyhole size={14} aria-hidden="true" />
                密钥只保存在这台电脑
              </li>
              <li>
                <Check size={14} aria-hidden="true" />
                设置一次，所有研究通用
              </li>
            </ul>
          </aside>

          <form className="config-form" onSubmit={handleSave} noValidate>
            <div className="form-heading">
              <div>
                <h2>模型连接</h2>
                <p>支持 OpenAI 兼容接口和 Anthropic 接口。</p>
              </div>
            </div>

            <fieldset className="field">
              <legend>接口协议</legend>
              <div className="segmented" role="group" aria-label="接口协议">
                <button
                  type="button"
                  className={form.protocol === 'openai' ? 'is-selected' : ''}
                  aria-pressed={form.protocol === 'openai'}
                  onClick={() => update('protocol', 'openai')}
                >
                  OpenAI 兼容
                </button>
                <button
                  type="button"
                  className={form.protocol === 'anthropic' ? 'is-selected' : ''}
                  aria-pressed={form.protocol === 'anthropic'}
                  onClick={() => update('protocol', 'anthropic')}
                >
                  Anthropic
                </button>
              </div>
            </fieldset>

            <label className="field">
              <span>服务地址</span>
              <input
                value={form.baseUrl}
                onChange={(event) => update('baseUrl', event.target.value)}
                onBlur={() => {
                  // 地址改动后重新发现，确保列表来自表单里当前的地址。
                  if (form.baseUrl.trim() !== discoveredUrlRef.current) void refreshModels();
                }}
                placeholder={
                  form.protocol === 'anthropic'
                    ? 'https://api.anthropic.com'
                    : 'https://api.openai.com/v1'
                }
                spellCheck={false}
                autoComplete="off"
                inputMode="url"
              />
              <small>填到服务根路径即可，研究台会自己补上接口路径。</small>
            </label>

            <div className="field">
              <span className="field-label-row">
                <span id="desk-model-name-label">模型名称</span>
                <button
                  type="button"
                  className="text-button"
                  onClick={() => void refreshModels()}
                  disabled={discover === 'loading'}
                >
                  <RefreshCw size={13} className={discover === 'loading' ? 'spin' : ''} aria-hidden="true" />
                  刷新
                </button>
              </span>
              <input
                id="desk-model-name"
                aria-labelledby="desk-model-name-label"
                value={form.model}
                onChange={(event) => update('model', event.target.value)}
                placeholder={form.protocol === 'anthropic' ? 'claude-sonnet-4-5' : 'gpt-5'}
                spellCheck={false}
                autoComplete="off"
                list="desk-model-options"
              />
              <datalist id="desk-model-options">
                {form.debate.available.map((id) => (
                  <option key={id} value={id} />
                ))}
              </datalist>
              {modelMissing ? (
                <small className="field-warn" role="status">
                  {missingNote}
                </small>
              ) : null}
              {discover === 'error' ? (
                <small className="field-warn" role="status">
                  暂时连不上模型服务，可手动填写
                </small>
              ) : null}
              {discover === 'loading' ? <small>正在读取 Magpie 的模型列表…</small> : null}
            </div>

            <label className="field">
              <span>API 密钥</span>
              <span className="password-field">
                <input
                  type={showKey ? 'text' : 'password'}
                  value={form.apiKey}
                  onChange={(event) => update('apiKey', event.target.value)}
                  placeholder={modelSaved ? '已保存，留空保持不变' : '粘贴你的 API 密钥'}
                  autoComplete="off"
                  spellCheck={false}
                />
                <button
                  type="button"
                  className="reveal-button"
                  onClick={() => setShowKey((value) => !value)}
                  aria-label={showKey ? '隐藏密钥' : '显示密钥'}
                >
                  {showKey ? <EyeOff size={15} aria-hidden="true" /> : <Eye size={15} aria-hidden="true" />}
                </button>
              </span>
              <small>本地服务若不需要密钥，可以留空。</small>
            </label>

            <details className="advanced">
              <summary>
                <span>高级 · 解析与辩论</span>
                <ChevronDown size={15} aria-hidden="true" />
              </summary>
              <div className="advanced-body">
                <p>不填也能开始；之后可以在书架里手动解析 PDF。</p>
                <label className="field">
                  <span>解析方式</span>
                  <select
                    value={form.parsing.kind}
                    onChange={(event) =>
                      updateParsing('kind', event.target.value as 'oxr' | 'mineru')
                    }
                  >
                    <option value="oxr">OXR</option>
                    <option value="mineru">MinerU</option>
                  </select>
                </label>
                <label className="field">
                  <span>解析服务地址</span>
                  <input
                    value={form.parsing.baseUrl}
                    onChange={(event) => updateParsing('baseUrl', event.target.value)}
                    placeholder={
                      form.parsing.kind === 'oxr'
                        ? 'https://oxr.example.com'
                        : 'https://mineru.net/api/v4'
                    }
                    spellCheck={false}
                    autoComplete="off"
                    inputMode="url"
                  />
                </label>
                <label className="field">
                  <span>解析服务 Token</span>
                  <input
                    type="password"
                    value={form.parsing.token}
                    onChange={(event) => updateParsing('token', event.target.value)}
                    placeholder={pdfSaved ? '已保存，留空保持不变' : '可留空'}
                    spellCheck={false}
                    autoComplete="off"
                  />
                </label>
                <div className="debate-fields">
                  <p className="debate-title">辩论用的另外两个模型（自动选好，可改）</p>
                  <label className="field">
                    <span>主反方</span>
                    <select
                      value={form.debate.skeptic}
                      onChange={(event) => updateDebate('skeptic', event.target.value)}
                    >
                      <option value="">自动选择</option>
                      {debateOptions.map((id) => (
                        <option key={id} value={id}>
                          {id}
                        </option>
                      ))}
                    </select>
                    {skepticMissing ? (
                      <small className="field-warn" role="status">
                        {missingNote}
                      </small>
                    ) : null}
                  </label>
                  <label className="field">
                    <span>裁决者</span>
                    <select
                      value={form.debate.judge}
                      onChange={(event) => updateDebate('judge', event.target.value)}
                    >
                      <option value="">自动选择</option>
                      {debateOptions.map((id) => (
                        <option key={id} value={id}>
                          {id}
                        </option>
                      ))}
                    </select>
                    {judgeMissing ? (
                      <small className="field-warn" role="status">
                        {missingNote}
                      </small>
                    ) : null}
                  </label>
                  {debateWarning ? (
                    <p className="debate-warning" role="status">
                      {debateWarning}
                    </p>
                  ) : null}
                </div>
              </div>
            </details>

            <div className="form-heading">
              <div>
                <h2>研究台默认</h2>
                <p>决定新研究怎么开始。</p>
              </div>
            </div>

            <fieldset className="field">
              <legend>默认运行模式</legend>
              <div className="segmented" role="radiogroup" aria-label="默认运行模式">
                {(['fast', 'full'] as RunMode[]).map((mode) => (
                  <button
                    key={mode}
                    type="button"
                    role="radio"
                    className={form.runModeForNewProject === mode ? 'is-selected' : ''}
                    aria-checked={form.runModeForNewProject === mode}
                    onClick={() => update('runModeForNewProject', mode)}
                  >
                    {RUN_MODE_LABELS[mode]}（{RUN_MODE_TIMES[mode]}）
                  </button>
                ))}
              </div>
            </fieldset>

            <label className="run-mode-ask">
              <input
                type="checkbox"
                checked={askBeforeNewRun}
                onChange={(event) => {
                  const next = event.target.checked;
                  setAskBeforeNewRun(next);
                  localSet(RUN_MODE_ASK_KEY, next ? '1' : '0');
                }}
              />
              每次开始研究前确认运行模式
            </label>

            <div className="form-message" aria-live="polite">
              {error ? (
                <div className="inline-alert error" role="alert">
                  <X size={15} aria-hidden="true" />
                  <span>{error}</span>
                </div>
              ) : null}
              {testState.state === 'testing' ? (
                <div className="inline-status">
                  <Loader2 size={15} className="spin" aria-hidden="true" />
                  <span>正在保存并测试连接…</span>
                </div>
              ) : null}
              {testState.state === 'ok' ? (
                <div className="inline-alert ok" role="status">
                  <Check size={15} aria-hidden="true" />
                  <span>{testState.message}</span>
                </div>
              ) : null}
              {testState.state === 'error' ? (
                <div className="inline-alert error" role="alert">
                  <X size={15} aria-hidden="true" />
                  <span>{testState.message}</span>
                </div>
              ) : null}
            </div>

            <footer className="form-actions">
              <button
                type="button"
                className="button button-quiet"
                disabled={busy}
                onClick={handleTest}
              >
                {testState.state === 'testing' ? '测试中…' : '测试连接'}
              </button>
              <button type="submit" className="button button-primary" disabled={busy}>
                {busy ? (
                  <Loader2 size={16} className="spin" aria-hidden="true" />
                ) : null}
                {firstRun ? '保存并进入研究台' : '保存设置'}
                {!busy ? <ArrowRight size={16} aria-hidden="true" /> : null}
              </button>
            </footer>
            <p className="test-note">测试连接会先保存这份设置。</p>
          </form>
        </section>
      </main>
    </div>
  );
}
