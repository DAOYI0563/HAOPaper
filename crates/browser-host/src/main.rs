#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
use anyhow::{Context, Result, bail};
use haopaper_browser_host::*;
use serde_json::{Value, json};

fn main() {
    if let Err(error) = start() {
        eprintln!("HAOPaper browser host: {error:#}");
        std::process::exit(1);
    }
}
fn start() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    if args.first().is_some_and(|a| a == "--unregister") {
        #[cfg(windows)]
        windows::unregister()?;
        return Ok(());
    }
    if args.first().is_some_and(|a| a == "--register") {
        #[cfg(windows)]
        {
            let desktop = args.get(1).context("需要桌面程序路径")?;
            let chromium_ids = if args.len() > 2 {
                args.iter().skip(2).cloned().collect()
            } else {
                load::<Registration>(&directory()?.join("registration.json"))
                    .map(|r| r.chromium_ids)
                    .unwrap_or_default()
            };
            windows::register(&Registration {
                desktop_executable: desktop.into(),
                host_executable: std::env::current_exe()?,
                chromium_ids,
                firefox_ids: vec![FIREFOX_ID.into()],
            })?;
            return Ok(());
        }
    }
    let config: Registration = load(&directory()?.join("registration.json"))?;
    config.validate()?;
    let caller = config.caller(&args)?;
    let Some(hello) = read_frame(&mut std::io::stdin().lock())? else {
        return Ok(());
    };
    if hello["version"] != 1 || hello["kind"] != "hello" || hello["extension_id"] != caller {
        bail!("浏览器握手身份或协议版本不匹配");
    }
    haopaper_domain::stable_id(hello["session_id"].as_str().context("缺少浏览器会话")?)?;
    haopaper_domain::stable_id(hello["profile_id"].as_str().context("缺少配置文件会话")?)?;
    #[cfg(windows)]
    {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()?;
        if let Err(error) = runtime.block_on(bridge(config, hello)) {
            write_frame(
                &mut std::io::stdout().lock(),
                &json!({"version":1,"kind":"hello_ack","ready":false,"message":format!("桌面应用未就绪：{error}")}),
            )?;
        }
        return Ok(());
    }
    #[cfg(not(windows))]
    bail!("浏览器连接组件仅支持 Windows");
}

#[cfg(windows)]
async fn bridge(config: Registration, hello: Value) -> Result<()> {
    use tokio::net::windows::named_pipe::ClientOptions;
    let location: BridgeLocation = load(&directory()?.join("active.json"))?;
    if location.pipe_name != windows::pipe_name(&location.workspace_id)? {
        bail!("桌面连接不属于当前用户");
    }
    let mut pipe = ClientOptions::new().open(&location.pipe_name)?;
    windows::verify_server(&pipe, &config.desktop_executable, location.process_id)?;
    write_frame_async(&mut pipe, &hello).await?;
    let (mut reader, mut writer) = tokio::io::split(pipe);
    let (sender, mut incoming) = tokio::sync::mpsc::channel(8);
    std::thread::spawn(move || {
        let mut input = std::io::stdin().lock();
        loop {
            match read_frame(&mut input) {
                Ok(Some(message)) => {
                    if sender.blocking_send(message).is_err() {
                        break;
                    }
                }
                _ => break,
            }
        }
    });
    // A frame reader is never cancelled between its length prefix and payload.
    let mut outgoing = tokio::spawn(async move {
        while let Some(frame) = read_frame_async(&mut reader).await? {
            write_frame(&mut std::io::stdout().lock(), &frame)?;
        }
        Ok::<(), anyhow::Error>(())
    });
    loop {
        tokio::select! {
            result=&mut outgoing=>{result??;break;},
            input=incoming.recv()=>{let Some(input)=input else{outgoing.abort();break;};if let Err(error)=write_frame_async(&mut writer,&input).await{outgoing.abort();return Err(error);}}
        }
    }
    Ok(())
}
