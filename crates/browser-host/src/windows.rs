use super::*;
use std::{ffi::c_void, os::windows::io::AsRawHandle};
use tokio::net::windows::named_pipe::{NamedPipeClient, NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    System::{
        Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
        Threading::{
            GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
            QueryFullProcessImageNameW,
        },
    },
};

pub fn current_user_sid() -> Result<String> {
    unsafe { sid_for_process(GetCurrentProcess()) }
}
unsafe fn sid_for_process(process: HANDLE) -> Result<String> {
    let mut token = std::ptr::null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        bail!("无法读取当前用户令牌");
    }
    let result = (|| -> Result<String> {
        let mut required = 0;
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut required) };
        if required == 0 {
            bail!("用户令牌没有 SID 信息");
        }
        let mut storage = vec![0usize; (required as usize).div_ceil(std::mem::size_of::<usize>())];
        if unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                storage.as_mut_ptr().cast(),
                required,
                &mut required,
            )
        } == 0
        {
            bail!("用户 SID 查询失败");
        }
        let user = unsafe { &*storage.as_ptr().cast::<TOKEN_USER>() };
        let mut raw = std::ptr::null_mut();
        if unsafe { ConvertSidToStringSidW(user.User.Sid, &mut raw) } == 0 {
            bail!("用户 SID 转换失败");
        }
        let mut length = 0;
        while unsafe { *raw.add(length) } != 0 {
            length += 1;
        }
        let text = String::from_utf16_lossy(unsafe { std::slice::from_raw_parts(raw, length) });
        unsafe { LocalFree(raw.cast()) };
        Ok(text)
    })();
    unsafe { CloseHandle(token) };
    result
}

pub fn pipe_name(workspace: &str) -> Result<String> {
    haopaper_domain::stable_id(workspace)?;
    Ok(format!(
        "\\\\.\\pipe\\HAOPaper-{}-{workspace}",
        current_user_sid()?
    ))
}
pub fn create_server(name: &str, first: bool) -> Result<NamedPipeServer> {
    let sid = current_user_sid()?;
    let expected = format!("\\\\.\\pipe\\HAOPaper-{sid}-");
    if !name.starts_with(&expected) {
        bail!("命名管道不属于当前 Windows 用户");
    }
    let sddl = format!("D:P(A;;GA;;;{sid})")
        .encode_utf16()
        .chain([0])
        .collect::<Vec<_>>();
    let mut descriptor = std::ptr::null_mut();
    if unsafe {
        ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            1,
            &mut descriptor,
            std::ptr::null_mut(),
        )
    } == 0
    {
        bail!("无法建立当前用户的管道访问控制");
    }
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: descriptor,
        bInheritHandle: 0,
    };
    let result = unsafe {
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                name,
                (&mut attributes as *mut SECURITY_ATTRIBUTES).cast::<c_void>(),
            )
    };
    unsafe { LocalFree(descriptor) };
    Ok(result?)
}

fn verify_process(pid: u32, expected: &Path) -> Result<()> {
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if handle.is_null() {
        bail!("无法核对连接组件的进程身份");
    }
    let result = (|| -> Result<()> {
        if unsafe { sid_for_process(handle) }? != current_user_sid()? {
            bail!("连接进程不属于当前 Windows 用户");
        }
        let mut buffer = vec![0u16; 32768];
        let mut length = buffer.len() as u32;
        if unsafe { QueryFullProcessImageNameW(handle, 0, buffer.as_mut_ptr(), &mut length) } == 0 {
            bail!("无法核对连接组件的程序路径");
        }
        let actual = std::fs::canonicalize(PathBuf::from(String::from_utf16_lossy(
            &buffer[..length as usize],
        )))?;
        let expected = std::fs::canonicalize(expected)?;
        if actual.to_string_lossy().to_lowercase() != expected.to_string_lossy().to_lowercase() {
            bail!("管道对端不是已注册的 HAOPaper 程序");
        }
        Ok(())
    })();
    unsafe { CloseHandle(handle) };
    result
}
pub fn verify_server(pipe: &NamedPipeClient, expected: &Path, process_id: u32) -> Result<()> {
    let mut actual = 0;
    if unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle() as HANDLE, &mut actual) } == 0
        || actual != process_id
    {
        bail!("桌面连接信息已过期，请重新连接");
    }
    verify_process(actual, expected)
}
pub fn verify_client(pipe: &NamedPipeServer, expected: &Path) -> Result<()> {
    let mut pid = 0;
    if unsafe { GetNamedPipeClientProcessId(pipe.as_raw_handle() as HANDLE, &mut pid) } == 0 {
        bail!("无法识别浏览器连接组件");
    }
    verify_process(pid, expected)
}

pub fn register(config: &Registration) -> Result<()> {
    config.validate()?;
    let directory = directory()?;
    std::fs::create_dir_all(&directory)?;
    // Chromium's Windows launcher may use cmd.exe. Rust canonical paths use a
    // verbatim prefix that CreateProcess accepts but cmd.exe cannot launch.
    let executable = launcher_path(&config.host_executable);
    let chromium = serde_json::json!({"name":HOST_NAME,"description":"HAOPaper browser connection","path":executable,"type":"stdio","allowed_origins":config.chromium_ids.iter().map(|id|format!("chrome-extension://{id}/")).collect::<Vec<_>>()});
    let firefox = serde_json::json!({"name":HOST_NAME,"description":"HAOPaper browser connection","path":executable,"type":"stdio","allowed_extensions":config.firefox_ids});
    save(&directory.join("chromium.json"), &chromium)?;
    save(&directory.join("firefox.json"), &firefox)?;
    save(&directory.join("registration.json"), config)?;
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    for (vendor, manifest) in [
        ("Google\\Chrome", "chromium.json"),
        ("Microsoft\\Edge", "chromium.json"),
        ("Mozilla", "firefox.json"),
    ] {
        let (key, _) = user.create_subkey(format!(
            "Software\\{vendor}\\NativeMessagingHosts\\{HOST_NAME}"
        ))?;
        key.set_value("", &directory.join(manifest).to_string_lossy().as_ref())?;
    }
    Ok(())
}
fn launcher_path(path: &std::path::Path) -> String {
    let path = path.to_string_lossy();
    if let Some(unc) = path.strip_prefix(r"\\?\UNC\") {
        format!(r"\\{unc}")
    } else {
        path.strip_prefix(r"\\?\").unwrap_or(&path).to_owned()
    }
}

#[cfg(test)]
#[test]
fn browser_launcher_paths_support_local_and_unc_installations() {
    assert_eq!(
        launcher_path(std::path::Path::new(r"\\?\D:\Research Tools\host.exe")),
        r"D:\Research Tools\host.exe"
    );
    assert_eq!(
        launcher_path(std::path::Path::new(r"\\?\UNC\server\apps\host.exe")),
        r"\\server\apps\host.exe"
    );
}
pub fn unregister() -> Result<()> {
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    for vendor in ["Google\\Chrome", "Microsoft\\Edge", "Mozilla"] {
        let path = format!("Software\\{vendor}\\NativeMessagingHosts\\{HOST_NAME}");
        if user.open_subkey(&path).is_ok() {
            user.delete_subkey_all(path)?;
        }
    }
    Ok(())
}
pub fn default_browser() -> Result<(String, String)> {
    let user = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    let key = user.open_subkey(
        "Software\\Microsoft\\Windows\\Shell\\Associations\\UrlAssociations\\https\\UserChoice",
    )?;
    let prog_id: String = key.get_value("ProgId")?;
    let lower = prog_id.to_lowercase();
    let family = if lower.starts_with("msedge") {
        "edge"
    } else if lower.starts_with("chromehtml") {
        "chrome"
    } else if lower.starts_with("firefoxurl") {
        "firefox"
    } else {
        "unsupported"
    };
    Ok((family.into(), prog_id))
}
