use super::*;
use haopaper_browser_host::{BridgeLocation, FIREFOX_ID, Registration};
use std::path::PathBuf;
use tokio::sync::{mpsc, oneshot};

struct Connection {
    id: String,
    session: BrowserSession,
    sender: mpsc::Sender<Value>,
}
struct AbortReader(tokio::task::JoinHandle<Result<()>>);
impl Drop for AbortReader {
    fn drop(&mut self) {
        self.0.abort();
    }
}
pub struct BrowserBroker {
    store: Arc<Store>,
    desktop: PathBuf,
    host: PathBuf,
    connections: Mutex<BTreeMap<String, Connection>>,
    pending: Mutex<BTreeMap<String, oneshot::Sender<BrowserActionRecord>>>,
    stopping: AtomicBool,
    stop: Notify,
}
impl BrowserBroker {
    pub fn new(store: Arc<Store>, desktop: PathBuf, host: PathBuf) -> Arc<Self> {
        Arc::new(Self {
            store,
            desktop,
            host,
            connections: Mutex::new(BTreeMap::new()),
            pending: Mutex::new(BTreeMap::new()),
            stopping: AtomicBool::new(false),
            stop: Notify::new(),
        })
    }
    pub fn stop(&self) {
        self.stopping.store(true, Ordering::SeqCst);
        self.stop.notify_waiters();
    }
    fn notify_receipt(&self, record: BrowserActionRecord) -> Result<()> {
        if let Some(sender) = self
            .pending
            .lock()
            .map_err(|_| anyhow::anyhow!("浏览器等待队列异常"))?
            .remove(&record.id)
        {
            let _ = sender.send(record);
        }
        Ok(())
    }
    pub fn setup(&self) -> Result<()> {
        let config = Registration {
            desktop_executable: self.desktop.clone(),
            host_executable: self.host.clone(),
            chromium_ids: self.store.settings()?.browser.chromium_extension_ids,
            firefox_ids: vec![FIREFOX_ID.into()],
        };
        #[cfg(windows)]
        {
            haopaper_browser_host::windows::register(&config)?;
            self.focus()?;
            return Ok(());
        }
        #[cfg(not(windows))]
        {
            let _ = config;
            bail!("网页连接组件仅支持 Windows");
        }
    }
    pub fn focus(&self) -> Result<()> {
        #[cfg(windows)]
        {
            let location = BridgeLocation {
                pipe_name: haopaper_browser_host::windows::pipe_name(&self.store.instance_id)?,
                workspace_id: self.store.instance_id.clone(),
                process_id: std::process::id(),
            };
            haopaper_browser_host::save(
                &haopaper_browser_host::directory()?.join("active.json"),
                &location,
            )?;
        }
        Ok(())
    }
    pub fn status(&self) -> Result<BrowserStatus> {
        #[cfg(windows)]
        let (browser, prog_id) = haopaper_browser_host::windows::default_browser()
            .unwrap_or_else(|_| ("unsupported".into(), "未能读取系统默认浏览器".into()));
        #[cfg(not(windows))]
        let (browser, prog_id) = ("unsupported".to_owned(), "非 Windows 环境".to_owned());
        let settings = self.store.settings()?.browser;
        let sessions = self.store.browser_sessions()?;
        let candidates = sessions
            .iter()
            .filter(|s| {
                s.state == "connected"
                    && s.browser == browser
                    && settings
                        .selected_profile_id
                        .as_ref()
                        .is_none_or(|id| id == &s.profile_id)
            })
            .collect::<Vec<_>>();
        let reason = if !settings.enabled {
            Some("尚未启用研究网页连接".into())
        } else if browser == "unsupported" {
            Some("当前默认浏览器尚未适配，支持 Edge、Chrome 与 Firefox".into())
        } else if candidates.len() > 1 {
            Some("有多个浏览器配置文件连接，请选择本次研究使用的会话".into())
        } else if candidates.is_empty() {
            Some("请安装配套扩展，并在所选浏览器配置文件中连接桌面应用".into())
        } else if candidates[0].origins.is_empty() {
            Some("扩展已连接，尚未授予研究网页访问权限".into())
        } else {
            None
        };
        Ok(BrowserStatus {
            default_browser: browser,
            default_progid: prog_id,
            host_registered: self.host.is_file()
                && haopaper_browser_host::directory()?
                    .join("registration.json")
                    .is_file(),
            automation_ready: reason.is_none(),
            selected_profile_id: settings.selected_profile_id,
            sessions,
            reason,
        })
    }
    fn selected(&self, capability: &str) -> Result<(BrowserSession, mpsc::Sender<Value>, String)> {
        let status = self.status()?;
        if !status.automation_ready {
            return Err(haopaper_literature::search::ServiceWait {
                message: status.reason.unwrap_or_else(|| "浏览器连接待就绪".into()),
                retry_after_seconds: 30,
            }
            .into());
        }
        let connections = self
            .connections
            .lock()
            .map_err(|_| anyhow::anyhow!("浏览器连接状态异常"))?;
        let candidates = connections
            .values()
            .filter(|c| {
                c.session.browser == status.default_browser
                    && status
                        .selected_profile_id
                        .as_ref()
                        .is_none_or(|id| id == &c.session.profile_id)
                    && c.session.capabilities.iter().any(|c| c == capability)
            })
            .collect::<Vec<_>>();
        if candidates.len() != 1 {
            bail!("当前浏览器会话或所需操作能力尚未核对");
        }
        Ok((
            candidates[0].session.clone(),
            candidates[0].sender.clone(),
            candidates[0].id.clone(),
        ))
    }
    pub async fn execute(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        scope: &str,
        action: &BrowserAction,
    ) -> Result<BrowserActionRecord> {
        action.validate()?;
        if let Some(existing) = self.store.browser_action(&task.project_id, &task.id)? {
            // An interrupted click or fill is never sent a second time.
            return Ok(existing);
        }
        let (session, sender, connection_id) = self.selected(action.capability())?;
        let message = json!({"version":1,"kind":"action","id":task.id,"task_id":scope,"session_id":session.session_id,"action":action});
        if serde_json::to_vec(&message)?.len() > haopaper_browser_host::MAX_FRAME {
            bail!("网页动作超过单条消息大小，请缩小输入范围");
        }
        self.store.reserve_browser_action(
            task,
            attempt,
            scope,
            &session.session_id,
            &connection_id,
            action,
        )?;
        let (send, receive) = oneshot::channel();
        self.pending
            .lock()
            .map_err(|_| anyhow::anyhow!("浏览器等待队列异常"))?
            .insert(task.id.clone(), send);
        if sender.send(message).await.is_err() {
            self.store.mark_browser_unknown(
                &session.session_id,
                &connection_id,
                "浏览器连接中断，等待核对动作回执",
            )?;
        }
        match tokio::time::timeout(std::time::Duration::from_secs(60), receive).await {
            Ok(Ok(record)) => Ok(record),
            _ => {
                self.pending
                    .lock()
                    .map_err(|_| anyhow::anyhow!("浏览器队列异常"))?
                    .remove(&task.id);
                self.store.mark_browser_unknown(
                    &session.session_id,
                    &connection_id,
                    "没有收到网页动作终态，先核对已有回执",
                )?;
                self.store
                    .browser_action(&task.project_id, &task.id)?
                    .context("网页动作意图缺失")
            }
        }
    }

    #[cfg(windows)]
    pub async fn run(self: Arc<Self>) -> Result<()> {
        use haopaper_browser_host::windows::create_server;
        self.store.recover_browser_connections()?;
        let name = haopaper_browser_host::windows::pipe_name(&self.store.instance_id)?;
        let mut listener = create_server(&name, true)?;
        self.focus()?;
        let mut clients = tokio::task::JoinSet::new();
        loop {
            tokio::select! {
                _=self.stop.notified()=>{if self.stopping.load(Ordering::SeqCst){break;}},
                result=clients.join_next(),if !clients.is_empty()=>{if let Some(Err(error))=result{tracing::error!("浏览器连接任务异常: {error}");}},
                ready=listener.connect()=>{
                    ready?;let connected=listener;listener=create_server(&name,false)?;
                    let broker=self.clone();clients.spawn(async move{if let Err(error)=broker.connection(connected).await{tracing::warn!("浏览器连接结束: {error}");}});
                }
            }
        }
        clients.abort_all();
        self.store.recover_browser_connections()?;
        Ok(())
    }
    #[cfg(windows)]
    async fn connection(
        self: Arc<Self>,
        mut pipe: tokio::net::windows::named_pipe::NamedPipeServer,
    ) -> Result<()> {
        use haopaper_browser_host::{read_frame_async, write_frame_async};
        haopaper_browser_host::windows::verify_client(&pipe, &self.host)?;
        let hello = tokio::time::timeout(
            std::time::Duration::from_secs(10),
            read_frame_async(&mut pipe),
        )
        .await??
        .context("浏览器未发送握手")?;
        let mut session = self.hello(&hello)?;
        let connection_id = new_id();
        let (sender, mut outgoing) = mpsc::channel(16);
        self.store.save_browser_session(&session)?;
        self.connections
            .lock()
            .map_err(|_| anyhow::anyhow!("会话登记异常"))?
            .insert(
                session.session_id.clone(),
                Connection {
                    id: connection_id.clone(),
                    session: session.clone(),
                    sender,
                },
            );
        let (mut reader, mut writer) = tokio::io::split(pipe);
        let (incoming_send, mut incoming) = mpsc::channel(16);
        let reader = AbortReader(tokio::spawn(async move {
            while let Some(frame) = read_frame_async(&mut reader).await? {
                if incoming_send.send(frame).await.is_err() {
                    break;
                }
            }
            Ok::<(), anyhow::Error>(())
        }));
        let result=async{
        write_frame_async(&mut writer,&json!({"version":1,"kind":"hello_ack","ready":true,"workspace_id":self.store.instance_id,"message":"已连接 HAOPaper"})).await?;
            loop{tokio::select!{
                message=outgoing.recv()=>{let Some(message)=message else{break;};write_frame_async(&mut writer,&message).await?;},
                message=incoming.recv()=>{
                    let Some(message)=message else{break;};
                    if message["version"]!=1{bail!("浏览器消息版本发生变化");}
                    if message["kind"]=="capabilities"{
                        let updated=self.hello(&message)?;
                        if updated.session_id!=session.session_id||updated.profile_id!=session.profile_id{bail!("连接期间浏览器会话身份发生变化");}
                        session.capabilities=updated.capabilities;session.origins=updated.origins;session.last_seen=now();
                        {
                            let mut connections=self.connections.lock().map_err(|_|anyhow::anyhow!("会话状态异常"))?;
                            let Some(connection)=connections.get_mut(&session.session_id).filter(|c|c.id==connection_id) else {break;};
                            connection.session=session.clone();
                        }
                        self.store.save_browser_session(&session)?;
                    }else if message["kind"]=="receipt"{
                        let id=message["id"].as_str().context("浏览器回执缺少动作标识")?;
                        let record=self.store.save_browser_receipt(&session.session_id,id,&message)?;
                        // Acknowledgment is sent only after SQLite has committed the receipt.
                        self.notify_receipt(record)?;
                        write_frame_async(&mut writer,&json!({"version":1,"kind":"ack","id":id})).await?;
                    }
                }
            }}
            Ok::<(),anyhow::Error>(())
        }.await;
        drop(reader);
        let removed = {
            let mut connections = self
                .connections
                .lock()
                .map_err(|_| anyhow::anyhow!("会话状态异常"))?;
            if connections
                .get(&session.session_id)
                .is_some_and(|c| c.id == connection_id)
            {
                connections.remove(&session.session_id);
                true
            } else {
                false
            }
        };
        session.state = "disconnected".into();
        session.reason = Some("浏览器连接已关闭，未取得终态的动作需要核对".into());
        session.last_seen = now();
        if removed {
            self.store.save_browser_session(&session)?;
        }
        self.store.mark_browser_unknown(
            &session.session_id,
            &connection_id,
            "浏览器连接中断，未重放动作",
        )?;
        result
    }
    fn hello(&self, value: &Value) -> Result<BrowserSession> {
        if value["version"] != 1
            || !matches!(value["kind"].as_str(), Some("hello" | "capabilities"))
        {
            bail!("扩展协议不兼容");
        }
        let field = |key: &str| -> Result<String> {
            Ok(value[key]
                .as_str()
                .context(format!("扩展握手缺少 {key}"))?
                .into())
        };
        let session_id = field("session_id")?;
        let profile_id = field("profile_id")?;
        stable_id(&session_id)?;
        stable_id(&profile_id)?;
        let browser = field("browser")?;
        let extension_id = field("extension_id")?;
        let config = self.store.settings()?.browser;
        if browser == "firefox" {
            if extension_id != FIREFOX_ID {
                bail!("Firefox 扩展身份未登记");
            }
        } else if !["chrome", "edge"].contains(&browser.as_str())
            || !config.chromium_extension_ids.contains(&extension_id)
        {
            bail!("浏览器扩展身份未登记");
        }
        let capabilities: Vec<String> = serde_json::from_value(value["capabilities"].clone())?;
        let origins =
            serde_json::from_value(value.get("origins").cloned().unwrap_or_else(|| json!([])))?;
        Ok(BrowserSession {
            session_id,
            profile_id,
            browser,
            extension_id,
            extension_version: field("extension_version")?,
            capabilities,
            origins,
            state: "connected".into(),
            connected_at: now(),
            last_seen: now(),
            reason: None,
        })
    }
}

impl Engine {
    pub(crate) async fn perform_browser_action(
        &self,
        task: &ResearchTask,
        attempt: &TaskAttempt,
        usage: &mut Usage,
    ) -> Result<()> {
        let action: BrowserAction = serde_json::from_value(task.input["action"].clone())?;
        let scope = task.input["scope_id"]
            .as_str()
            .context("网页任务范围缺失")?;
        let record = self
            .browser()?
            .execute(task, attempt, scope, &action)
            .await?;
        if record.state == "unknown" || record.state == "dispatching" {
            return Err(crate::parsing::UnknownExternalOutcome(
                record
                    .reason
                    .unwrap_or_else(|| "网页动作结果不明，请先核对回执".into()),
            )
            .into());
        }
        if record.state != "completed" {
            bail!("{}", record.reason.as_deref().unwrap_or("网页操作待处理"));
        }
        let receipt = record.receipt.context("网页动作缺少原始回执")?;
        if matches!(action, BrowserAction::Snapshot { .. })
            && receipt["result"]["text"].as_str().is_none()
        {
            bail!("网页快照内容不在当前恢复点中，请重新读取页面，原动作不会重放");
        }
        let evidence = Record {
            id: new_id(),
            project_id: task.project_id.clone(),
            run_id: Some(task.run_id.clone()),
            branch_id: None,
            revision: 1,
            research_revision: task.research_revision,
            kind: if matches!(action, BrowserAction::Snapshot { .. }) {
                "browser_snapshot"
            } else {
                "browser_action"
            }
            .into(),
            title: format!("网页操作 · {}", action.capability()),
            body: receipt.clone(),
            evidence_kind: if matches!(action, BrowserAction::Snapshot { .. }) {
                EvidenceKind::Literature
            } else {
                EvidenceKind::Inference
            },
            applicability: Applicability::Current,
            source_refs: vec![],
            attempt_id: Some(attempt.id.clone()),
            created_at: now(),
        };
        if let BrowserAction::Reconcile { request_id } = &action {
            if let Some(prior) = receipt["result"]["receipt"].as_object() {
                if prior.get("state").and_then(Value::as_str) == Some("completed")
                    && !prior
                        .get("persisted")
                        .and_then(Value::as_bool)
                        .unwrap_or(false)
                {
                    let original = self
                        .store
                        .browser_action(&task.project_id, request_id)?
                        .context("原网页动作缺失")?;
                    let value = Value::Object(prior.clone());
                    if value["session_id"] == original.session_id && original.state != "completed" {
                        let recovered = self.store.save_browser_receipt(
                            &original.session_id,
                            request_id,
                            &value,
                        )?;
                        self.browser()?.notify_receipt(recovered)?;
                    }
                }
            }
        }
        self.store.complete_task(
            &task.id,
            &attempt.id,
            json!({"receipt":receipt}),
            vec![evidence],
            vec![],
            None,
            usage.clone(),
        )
    }
}
