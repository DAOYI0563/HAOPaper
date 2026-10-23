use anyhow::{Result, bail};
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Kept outside project/Git/backup roots. Windows DPAPI binds bytes to the current user.
pub struct CredentialStore {
    root: PathBuf,
}

impl CredentialStore {
    pub fn new(root: impl AsRef<Path>) -> Result<Self> {
        fs::create_dir_all(root.as_ref())?;
        Ok(Self {
            root: root.as_ref().into(),
        })
    }
    fn path(&self, reference: &str) -> Result<PathBuf> {
        if reference.is_empty()
            || reference.len() > 120
            || !reference
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
        {
            bail!("凭据引用只能使用字母、数字、下划线和连字符");
        }
        Ok(self.root.join(format!("{reference}.dpapi")))
    }
    pub fn exists(&self, reference: &str) -> Result<bool> {
        Ok(self.path(reference)?.is_file())
    }
    pub fn set(&self, reference: &str, secret: &str) -> Result<()> {
        let path = self.path(reference)?;
        if secret.is_empty() {
            bail!("凭据不能为空");
        }
        let encrypted = protect(secret.as_bytes())?;
        let temporary = path.with_extension(format!("{}.partial", haopaper_domain::new_id()));
        fs::write(&temporary, encrypted)?;
        fs::rename(&temporary, path)?;
        Ok(())
    }
    pub fn get(&self, reference: &str) -> Result<String> {
        let bytes = fs::read(self.path(reference)?)
            .map_err(|_| anyhow::anyhow!("凭据未绑定，请在模型与服务中重新填写"))?;
        Ok(String::from_utf8(unprotect(&bytes)?)?)
    }
}

#[cfg(windows)]
fn protect(input: &[u8]) -> Result<Vec<u8>> {
    crypt(input, true)
}
#[cfg(windows)]
fn unprotect(input: &[u8]) -> Result<Vec<u8>> {
    crypt(input, false)
}

#[cfg(windows)]
fn crypt(input: &[u8], protect: bool) -> Result<Vec<u8>> {
    use windows_sys::Win32::{
        Foundation::LocalFree,
        Security::Cryptography::{
            CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
        },
    };
    let mut source = CRYPT_INTEGER_BLOB {
        cbData: u32::try_from(input.len())?,
        pbData: input.as_ptr() as *mut u8,
    };
    let mut result = CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: std::ptr::null_mut(),
    };
    // DPAPI allocates the output. Copy it before releasing it with LocalFree.
    unsafe {
        let ok = if protect {
            CryptProtectData(
                &mut source,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        } else {
            CryptUnprotectData(
                &mut source,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut result,
            )
        };
        if ok == 0 {
            return Err(std::io::Error::last_os_error().into());
        }
        let bytes = std::slice::from_raw_parts(result.pbData, result.cbData as usize).to_vec();
        LocalFree(result.pbData.cast());
        Ok(bytes)
    }
}

#[cfg(not(windows))]
fn protect(_input: &[u8]) -> Result<Vec<u8>> {
    bail!("产品凭据必须在 Windows 当前用户环境中保存")
}
#[cfg(not(windows))]
fn unprotect(_input: &[u8]) -> Result<Vec<u8>> {
    bail!("Windows 凭据无法在其他系统解密，请在目标电脑重新绑定")
}
