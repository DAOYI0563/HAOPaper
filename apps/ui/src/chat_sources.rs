use crate::{api, app::Ui};
use haopaper_domain::*;
use leptos::{prelude::*, task::spawn_local};

// Render only validated internal citations as controls. All model text remains text.
#[component]
pub fn ChatContent(content: String) -> impl IntoView {
    let ui = expect_context::<Ui>();
    let mut pieces = Vec::new();
    let mut rest = content.as_str();
    while let Some(start) = rest.find("[") {
        let Some(mid_rel) = rest[start..].find("](haopaper://record/") else {
            break;
        };
        let mid = start + mid_rel;
        let path_start = mid + "](haopaper://record/".len();
        let Some(end_rel) = rest[path_start..].find(')') else {
            break;
        };
        let end = path_start + end_rel;
        let Some((id, rev)) = rest[path_start..end].rsplit_once('/') else {
            break;
        };
        let Ok(revision) = rev.parse::<u32>() else {
            break;
        };
        if id.is_empty()
            || id.len() > 128
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_'))
            || revision == 0
        {
            break;
        }
        pieces.push(view! {<span>{rest[..start].to_owned()}</span>}.into_any());
        let label = rest[start + 1..mid].to_owned();
        let reference = ObjectRef {
            id: id.into(),
            revision,
        };
        pieces.push(view!{<button class="text-link" on:click=move |_|{
            let reference=reference.clone();let project_id=ui.selected.get_untracked();
            spawn_local(async move {match api::rpc::<Record>(Command::Record{project_id:project_id.clone(),reference}).await{
                Ok(record)=>{if ui.selected.get_untracked()==project_id{ui.open_record(record)}},Err(e)=>ui.error.set(e)
            }});
        }>{label}</button>}.into_any());
        rest = &rest[end + 1..];
    }
    pieces.push(view! {<span>{rest.to_owned()}</span>}.into_any());
    view! {<p class="preserve-lines">{pieces}</p>}
}
