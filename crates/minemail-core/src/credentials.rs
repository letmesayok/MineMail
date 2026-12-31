use anyhow::{Context, Result};
use keyring::Entry;

const SERVICE_NAME: &str = "MineMail";

pub struct CredentialStore;

impl CredentialStore {
    pub fn save(key: &str, secret: &str) -> Result<()> {
        let entry = Entry::new(SERVICE_NAME, key).context("无法初始化 Windows 凭据条目")?;
        entry
            .set_password(secret)
            .context("保存邮箱凭据到 Windows 凭据管理器失败")
    }

    pub fn load(key: &str) -> Result<String> {
        let entry = Entry::new(SERVICE_NAME, key).context("无法初始化 Windows 凭据条目")?;
        entry
            .get_password()
            .context("从 Windows 凭据管理器读取邮箱凭据失败")
    }

    pub fn delete(key: &str) -> Result<()> {
        let entry = Entry::new(SERVICE_NAME, key).context("无法初始化 Windows 凭据条目")?;
        let _ = entry.delete_credential();
        Ok(())
    }
}
