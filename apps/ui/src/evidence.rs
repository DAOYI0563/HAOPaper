use crate::{api, app::Ui, reader::ReaderRequest};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local_scoped_with_cancellation as spawn_local};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

#[derive(Clone, Default, Deserialize, Serialize)]
struct RepairQueue {
    failures: Vec<Record>,
    source_pdfs: Vec<Artifact>,
}
fn object_ref(record: &Record) -> ObjectRef {
    ObjectRef {
        id: record.id.clone(),
        revision: record.revision,
    }
}

#[component]
pub fn EvidenceDetail(record: Record) -> impl IntoView {
    let ui = expect_context::<Ui>();
    let structured = record.kind == "evidence_claim";
    let project = StoredValue::new(record.project_id.clone());
    let reference = StoredValue::new(object_ref(&record));
    let body = StoredValue::new(record.body.clone());
    let status = RwSignal::new("accurate".to_owned());
    let note = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let error = RwSignal::new(String::new());
    let notice = RwSignal::new(String::new());
    let document = RwSignal::new(None::<Record>);
    let selected = RwSignal::new(None::<Record>);
    let reviews = RwSignal::new(Vec::<Record>::new());
    let refresh = RwSignal::new(0_u32);
    Effect::new(move |_| {
        refresh.get();
        spawn_local(async move {
            let data = body.get_value();
            if let Ok(doc_ref) = serde_json::from_value::<ObjectRef>(data["document_ref"].clone()) {
                match api::rpc(Command::Record {
                    project_id: project.get_value(),
                    reference: doc_ref,
                })
                .await
                {
                    Ok(doc) => document.set(Some(doc)),
                    Err(e) => error.set(e),
                }
            }
            if structured {
                let mut offset = 0;
                let mut matches = Vec::new();
                loop {
                    match api::rpc::<Page<Record>>(Command::Records {
                        project_id: project.get_value(),
                        kind: Some("evidence_review".into()),
                        query: String::new(),
                        offset,
                        limit: 100,
                    })
                    .await
                    {
                        Ok(page) => {
                            let count = page.items.len();
                            matches.extend(page.items.into_iter().filter(|r| {
                                r.body["evidence_ref"] == json!(reference.get_value())
                            }));
                            offset += count as u32;
                            if count == 0 || u64::from(offset) >= page.total {
                                break;
                            }
                        }
                        Err(e) => {
                            error.set(e);
                            break;
                        }
                    }
                }
                reviews.set(matches);
            }
        });
    });
    let extraction = record
        .body
        .get("extraction")
        .cloned()
        .unwrap_or(record.body.clone());
    let quote = extraction["quote"].as_str().unwrap_or("").to_owned();
    let conditions = extraction.get("conditions").cloned().unwrap_or(Value::Null);
    let block_id = extraction["block_id"].as_str().unwrap_or("").to_owned();
    let block = StoredValue::new(block_id.clone());
    let page = extraction["page"].as_u64();
    let mut refs = record.source_refs.clone();
    for key in ["document_ref", "work_ref", "source_ref", "paper_ref"] {
        if let Ok(r) = serde_json::from_value::<ObjectRef>(record.body[key].clone()) {
            if !refs.contains(&r) {
                refs.push(r);
            }
        }
    }
    view! {<section class="panel"><div class="panel-top"><h3>{record.title}</h3></div><div class="panel-body">
        <p>{format!("证据 {} / v{}",record.id,record.revision)}</p>
        <p>{format!("陈述：{}",extraction["statement"].as_str().unwrap_or("未提供"))}</p>
        <Show when=move||!structured><pre class="document-content">{record.body["markdown"].as_str().or_else(||record.body["text"].as_str()).or_else(||record.body["content"].as_str()).map(str::to_owned).unwrap_or_else(||serde_json::to_string_pretty(&record.body).unwrap_or_default())}</pre></Show>
        <div class="evidence-columns" style="display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,320px),1fr));gap:20px"><div>
        <Show when=move||structured><blockquote>{if quote.is_empty(){"此证据缺少原文引文".to_owned()}else{quote.clone()}}</blockquote><h4>"适用条件"</h4><pre class="document-content">{serde_json::to_string_pretty(&conditions).unwrap_or_default()}</pre>
        <p>{format!("页码：{} · 文本块：{}",page.map(|v|v.to_string()).unwrap_or_else(||"未提供".into()),block_id)}</p></Show>
        {move||document.get().map(|doc| {
            let source=doc.body["source_pdf"].as_str().unwrap_or("").to_owned();
            let text=doc.body["blocks"].as_array().map(|blocks|blocks.iter().filter(|b|b["id"].as_str()==Some(&block.get_value()) || (block.get_value().is_empty() && b["page"].as_u64()==page)).map(|b|format!("[页 {} · 块 {}]\n{}",b["page"],b["id"].as_str().unwrap_or(""),b["text"].as_str().unwrap_or(""))).collect::<Vec<_>>().join("\n\n")).unwrap_or_default();
            let source_reader = source.clone();
            let source_system = source.clone();
            view!{<h4>"解析原文"</h4><pre class="document-content">{text}</pre><div class="button-row"><button class="button" disabled=source.is_empty() on:click=move |_|{let artifact_id=source_reader.clone();let page_number=page.unwrap_or(1) as u32;ui.reader.set(Some(ReaderRequest{project_id:project.get_value(),artifact_id,page:page_number}));}>"在内置阅读器打开"</button><button class="button quiet" disabled=source.is_empty() on:click=move |_|{let artifact_id=source_system.clone();spawn_local(async move{if let Err(e)=api::invoke::<Value>("open_artifact_page",&json!({"projectId":project.get_value(),"artifactId":artifact_id,"page":page.unwrap_or(1)})).await{error.set(e)}});}>"用系统阅读器打开"</button></div>}
        })}
        </div><div><h4>"来源与文献引用"</h4>
        {refs.into_iter().map(|r|{let label=format!("{} / v{}",r.id,r.revision);view!{<button class="button quiet" on:click=move |_|{let r=r.clone();spawn_local(async move{match api::rpc::<Record>(Command::Record{project_id:project.get_value(),reference:r.clone()}).await{Ok(value)=>selected.set(Some(value)),Err(_)=>{if let Err(e)=api::invoke::<Value>("open_artifact_page",&json!({"projectId":project.get_value(),"artifactId":r.id,"page":page.unwrap_or(1)})).await{error.set(e);}}}});}>{label}</button>}}).collect_view()}
        {move||selected.get().map(|r|view!{<h4>{r.title}</h4><pre class="document-content">{serde_json::to_string_pretty(&r.body).unwrap_or_default()}</pre>})}
        <Show when=move||structured><h4>"人工核查（保留每次记录）"</h4>
        <form on:submit=move|ev|{ev.prevent_default();if busy.get_untracked(){return;}if status.get_untracked()!="accurate" && note.get_untracked().trim().is_empty(){error.set("发现问题时必须填写说明".into());return;}busy.set(true);error.set(String::new());spawn_local(async move{match api::rpc::<Value>(Command::ReviewEvidence{project_id:project.get_value(),reference:reference.get_value(),status:status.get_untracked(),note:note.get_untracked()}).await{Ok(v)=>{notice.set(format!("已保存，{} 个新颖性结论需要复核",v["invalidated_count"]));refresh.update(|v|*v+=1);},Err(e)=>error.set(e)}busy.set(false);});}>
            <select aria-label="核查状态" prop:value=move||status.get() on:change=move|e|status.set(event_target_value(&e))><option value="accurate">"准确"</option><option value="conditions_missing">"条件缺失"</option><option value="parse_error">"解析错误"</option><option value="rejected">"拒绝使用"</option></select>
            <textarea aria-label="核查说明" placeholder="有问题时必填：说明缺失条件、解析错误或拒绝原因" prop:value=move||note.get() on:input=move|e|note.set(event_target_value(&e))/>
            <button class="button primary" disabled=move||busy.get()>{move||if busy.get(){"正在保存…"}else{"保存人工核查"}}</button>
        </form>
        <p role="alert">{move||error.get()}</p><p role="status">{move||notice.get()}</p>
        <For each=move||reviews.get() key=|r|r.id.clone() children=|r|view!{<p>{format!("{} · {} · {}",r.created_at,r.body["status"].as_str().unwrap_or(""),r.body["note"].as_str().unwrap_or(""))}</p>}/></Show></div></div>
    </div></section>}
}

#[component]
pub fn LiteratureRepairQueue(project_id: String) -> impl IntoView {
    let ui = expect_context::<Ui>();
    let project = StoredValue::new(project_id);
    let data = RwSignal::new(RepairQueue::default());
    let selected = RwSignal::new(String::new());
    let action = RwSignal::new("download".to_owned());
    let source = RwSignal::new(String::new());
    let busy = RwSignal::new(false);
    let loading = RwSignal::new(false);
    let error = RwSignal::new(String::new());
    let notice = RwSignal::new(String::new());
    let refresh = RwSignal::new(0_u32);
    Effect::new(move |_| {
        refresh.get();
        let _ = ui.workspace.get().map(|w| w.last_event);
        loading.set(true);
        spawn_local(async move {
            match api::rpc(Command::LiteratureRepairQueue {
                project_id: project.get_value(),
            })
            .await
            {
                Ok(v) => data.set(v),
                Err(e) => error.set(e),
            }
            loading.set(false);
        });
    });
    view! {<section class="panel"><div class="panel-top"><h3>"文献证据修复队列"</h3><span class="small muted">{move||if loading.get(){"读取中…".into()}else if data.get().failures.is_empty(){"当前无失败项".into()}else{format!("{} 篇待修复", data.get().failures.len())}}</span></div><div class="panel-body">
        <Show when=move||loading.get()><p role="status" class="muted">"正在读取修复队列…"</p></Show>
        <Show when=move||!loading.get() && data.get().failures.is_empty()><p class="muted">"没有待修复的文献证据；出现下载、解析或引文定位失败时，会在此显示显式修复表单。"</p></Show>
        <Show when=move||!data.get().failures.is_empty()>
        <p class="muted mb-16">"每篇文献显示最新失败。修复会创建新任务；失败后需要再次显式提交。替换 PDF 会先核对论文身份。"</p>
        <form on:submit=move|ev|{ev.prevent_default();if busy.get_untracked(){return;}let Some(failed)=data.get_untracked().failures.into_iter().find(|r|r.id==selected.get_untracked())else{error.set("请选择失败文献".into());return;};let replacement=data.get_untracked().source_pdfs.into_iter().find(|a|a.id==source.get_untracked()).map(|a|ObjectRef{id:a.id,revision:a.revision});busy.set(true);error.set(String::new());spawn_local(async move{match api::rpc::<Value>(Command::RetryLiterature{project_id:project.get_value(),reference:object_ref(&failed),action:action.get_untracked(),replacement_source:replacement}).await{Ok(v)=>{notice.set(format!("修复任务已排队，{} 个新颖性结论需要复核",v["invalidated_count"]));refresh.update(|v|*v+=1);ui.refresh();},Err(e)=>error.set(e)}busy.set(false);});}>
            <label>"失败文献"<select required prop:value=move||selected.get() on:change=move|e|selected.set(event_target_value(&e))><option value="">"选择文献"</option><For each=move||data.get().failures key=|r|r.id.clone() children=|r|view!{<option value=r.id>{format!("{} · {} · {}",r.title,r.body["state"].as_str().unwrap_or(""),r.body["reason"].as_str().unwrap_or(""))}</option>}/></select></label>
            <label>"修复步骤"<select prop:value=move||action.get() on:change=move|e|action.set(event_target_value(&e))><option value="download">"重新下载"</option><option value="parse">"重新解析 PDF"</option><option value="locate">"重新定位引文"</option></select></label>
            <label>"替换来源 PDF（可选）"<select prop:value=move||source.get() on:change=move|e|source.set(event_target_value(&e))><option value="">"沿用当前来源"</option><For each=move||data.get().source_pdfs key=|a|a.id.clone() children=|a|view!{<option value=a.id>{a.original_name}</option>}/></select></label>
            <button type="button" class="button" disabled=move||busy.get() on:click=move |_|{busy.set(true);error.set(String::new());spawn_local(async move{let result=async{let paths:Vec<String>=api::invoke("pick_papers",&json!({"directory":false})).await?;if paths.is_empty(){return Ok::<(),String>(());}let _:Value=api::rpc(Command::ImportPapers{project_id:project.get_value(),paths}).await?;refresh.update(|v|*v+=1);notice.set("已导入，请在替换来源列表选择 PDF".into());Ok(())}.await;if let Err(e)=result{error.set(e)}busy.set(false);});}>"导入替换 PDF"</button>
            <button class="button primary" disabled=move||busy.get() || selected.get().is_empty()>{move||if busy.get(){"正在提交…"}else{"提交显式修复"}}</button>
        </form></Show><Show when=move||!error.get().is_empty()><p class="form-error" role="alert">{move||error.get()}</p></Show><Show when=move||!notice.get().is_empty()><p class="small muted mt-12" role="status">{move||notice.get()}</p></Show>
    </div></section>}
}
