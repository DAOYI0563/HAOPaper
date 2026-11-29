use haopaper_domain::*;
use serde::{Serialize, de::DeserializeOwned};
use wasm_bindgen::prelude::*;

#[wasm_bindgen(
    inline_js = "export async function command(name,args){if(!window.__TAURI__)throw new Error('请在 HAOPaper 桌面应用中打开此界面');return window.__TAURI__.core.invoke(name,args)} export async function subscribe(callback){const un=await window.__TAURI__.event.listen('research-update',event=>callback(event.payload));return ()=>{if(typeof un==='function')un();else if(un&&typeof un.unlisten==='function')un.unlisten();};}"
)]
extern "C" {
    #[wasm_bindgen(catch)]
    async fn command(name: &str, args: JsValue) -> Result<JsValue, JsValue>;
    #[wasm_bindgen(catch)]
    pub async fn subscribe(callback: &js_sys::Function) -> Result<JsValue, JsValue>;
}

pub async fn rpc<T: DeserializeOwned>(command_value: Command) -> Result<T, String> {
    rpc_with_id(command_value, new_id()).await
}

pub async fn rpc_with_id<T: DeserializeOwned>(
    command_value: Command,
    request_id: String,
) -> Result<T, String> {
    let envelope = CommandEnvelope {
        version: CONTRACT_VERSION,
        request_id,
        command: command_value,
    };
    invoke("dispatch", &serde_json::json!({"envelope":envelope})).await
}

pub async fn invoke<T: DeserializeOwned>(
    name: &str,
    args: &serde_json::Value,
) -> Result<T, String> {
    let args = args
        .serialize(&serde_wasm_bindgen::Serializer::json_compatible())
        .map_err(|e| e.to_string())?;
    let value = command(name, args).await.map_err(|e| {
        serde_wasm_bindgen::from_value::<AppError>(e.clone())
            .map(|e| e.message)
            .unwrap_or_else(|_| e.as_string().unwrap_or_else(|| format!("{e:?}")))
    })?;
    serde_wasm_bindgen::from_value(value).map_err(|e| format!("无法读取后台响应：{e}"))
}

pub fn local_get(key: &str) -> Option<String> {
    web_sys::window()?
        .local_storage()
        .ok()??
        .get_item(key)
        .ok()?
}
pub fn local_set(key: &str, value: &str) {
    if let Some(store) = web_sys::window().and_then(|w| w.local_storage().ok().flatten()) {
        let _ = store.set_item(key, value);
    }
}
