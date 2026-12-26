use crate::registry::validate_credential_ref;
use gitnest_core::{GitNestError, Result};
use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use uuid::Uuid;

const DPAPI_ENTROPY: &[u8] = b"GitNest.CredentialVault.v1";

/// 基于操作系统级 Windows DPAPI (`CryptProtectData` / `CryptUnprotectData`) 的加密凭据保险箱
#[derive(Debug, Clone)]
pub struct CredentialVault {
    vault_dir: PathBuf,
}

impl CredentialVault {
    pub fn new(vault_dir: PathBuf) -> Self {
        Self { vault_dir }
    }

    pub fn save_secret(&self, credential_ref: &str, plaintext: &str) -> Result<()> {
        validate_credential_ref(credential_ref)?;
        fs::create_dir_all(&self.vault_dir)?;
        let cipher = protect_bytes(plaintext.as_bytes())?;
        let target = self.secret_path(credential_ref);
        let tmp = self
            .vault_dir
            .join(format!(".{credential_ref}.{}.tmp", Uuid::new_v4()));
        {
            let mut file = File::create(&tmp)?;
            file.write_all(&cipher)?;
            file.sync_all()?;
        }
        if let Err(err) = fs::rename(&tmp, &target) {
            let _ = fs::remove_file(&tmp);
            return Err(GitNestError::Storage(format!(
                "保存凭据原子替换失败: {err}"
            )));
        }
        Ok(())
    }

    pub fn read_secret(&self, credential_ref: &str) -> Result<Option<String>> {
        validate_credential_ref(credential_ref)?;
        let target = self.secret_path(credential_ref);
        match fs::read(&target) {
            Ok(cipher) => {
                let plain = unprotect_bytes(&cipher, Some(DPAPI_ENTROPY))?;
                let text = String::from_utf8(plain)
                    .map_err(|e| GitNestError::Storage(format!("凭据 UTF-8 解码失败: {e}")))?;
                return Ok(Some(text));
            }
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                return Err(GitNestError::Storage(format!("读取凭据失败: {e}")));
            }
            Err(_) => {}
        }

        // 兼容读取旧版 Electron safeStorage 落盘的 `${credentialRef}.bin`（无自定义 Entropy）
        let legacy_target = self.legacy_bin_path(credential_ref);
        let cipher = match fs::read(&legacy_target) {
            Ok(b) => b,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(GitNestError::Storage(format!("读取旧版凭据失败: {e}"))),
        };
        let plain = unprotect_bytes(&cipher, None)
            .or_else(|_| unprotect_bytes(&cipher, Some(DPAPI_ENTROPY)))?;
        let text = String::from_utf8(plain)
            .map_err(|e| GitNestError::Storage(format!("旧版凭据 UTF-8 解码失败: {e}")))?;
        Ok(Some(text))
    }

    pub fn delete_secret(&self, credential_ref: &str) -> Result<()> {
        validate_credential_ref(credential_ref)?;
        for path in [
            self.secret_path(credential_ref),
            self.legacy_bin_path(credential_ref),
        ] {
            match fs::remove_file(path) {
                Ok(()) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(GitNestError::Storage(format!("删除凭据失败: {e}"))),
            }
        }
        Ok(())
    }

    fn secret_path(&self, credential_ref: &str) -> PathBuf {
        self.vault_dir.join(format!("{credential_ref}.dpapi"))
    }

    fn legacy_bin_path(&self, credential_ref: &str) -> PathBuf {
        self.vault_dir.join(format!("{credential_ref}.bin"))
    }
}

#[cfg(windows)]
fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>> {
    protect_bytes_with_entropy(plain, Some(DPAPI_ENTROPY))
}

#[cfg(windows)]
fn protect_bytes_with_entropy(plain: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>> {
    use std::ptr;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData,
    };

    struct BlobGuard(CRYPT_INTEGER_BLOB);
    impl Drop for BlobGuard {
        fn drop(&mut self) {
            if !self.0.pbData.is_null() {
                unsafe {
                    ptr::write_bytes(self.0.pbData, 0, self.0.cbData as usize);
                    LocalFree(self.0.pbData as _);
                }
                self.0.pbData = ptr::null_mut();
            }
        }
    }

    let mut input_vec = if plain.is_empty() {
        vec![0u8; 1]
    } else {
        plain.to_vec()
    };
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: plain.len() as u32,
        pbData: input_vec.as_mut_ptr(),
    };
    let mut entropy_vec = entropy.map(|e| e.to_vec());
    let entropy_blob = entropy_vec.as_mut().map(|v| CRYPT_INTEGER_BLOB {
        cbData: v.len() as u32,
        pbData: v.as_mut_ptr(),
    });
    let entropy_ptr = entropy_blob
        .as_ref()
        .map_or(ptr::null(), |b| b as *const CRYPT_INTEGER_BLOB);
    let mut out = BlobGuard(CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    });

    let ok = unsafe {
        CryptProtectData(
            &in_blob,
            ptr::null(),
            entropy_ptr,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out.0,
        )
    };
    input_vec.fill(0);
    if ok == 0 {
        return Err(GitNestError::Storage(format!(
            "Windows DPAPI 加密失败: {}",
            std::io::Error::last_os_error()
        )));
    }
    if out.0.pbData.is_null() || out.0.cbData == 0 {
        return Ok(Vec::new());
    }
    let slice = unsafe { std::slice::from_raw_parts(out.0.pbData, out.0.cbData as usize) };
    Ok(slice.to_vec())
}

#[cfg(windows)]
fn unprotect_bytes(cipher: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>> {
    use std::ptr;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptUnprotectData,
    };

    struct BlobGuard(CRYPT_INTEGER_BLOB);
    impl Drop for BlobGuard {
        fn drop(&mut self) {
            if !self.0.pbData.is_null() {
                unsafe {
                    ptr::write_bytes(self.0.pbData, 0, self.0.cbData as usize);
                    LocalFree(self.0.pbData as _);
                }
                self.0.pbData = ptr::null_mut();
            }
        }
    }

    if cipher.is_empty() {
        return Ok(Vec::new());
    }
    let mut in_vec = cipher.to_vec();
    let in_blob = CRYPT_INTEGER_BLOB {
        cbData: in_vec.len() as u32,
        pbData: in_vec.as_mut_ptr(),
    };
    let mut entropy_vec = entropy.map(|e| e.to_vec());
    let entropy_blob = entropy_vec.as_mut().map(|v| CRYPT_INTEGER_BLOB {
        cbData: v.len() as u32,
        pbData: v.as_mut_ptr(),
    });
    let entropy_ptr = entropy_blob
        .as_ref()
        .map_or(ptr::null(), |b| b as *const CRYPT_INTEGER_BLOB);
    let mut out = BlobGuard(CRYPT_INTEGER_BLOB {
        cbData: 0,
        pbData: ptr::null_mut(),
    });

    let ok = unsafe {
        CryptUnprotectData(
            &in_blob,
            ptr::null_mut(),
            entropy_ptr,
            ptr::null(),
            ptr::null(),
            CRYPTPROTECT_UI_FORBIDDEN,
            &mut out.0,
        )
    };
    if ok == 0 {
        return Err(GitNestError::Storage(format!(
            "Windows DPAPI 解密失败: {}",
            std::io::Error::last_os_error()
        )));
    }
    if out.0.pbData.is_null() || out.0.cbData == 0 {
        return Ok(Vec::new());
    }
    let slice = unsafe { std::slice::from_raw_parts(out.0.pbData, out.0.cbData as usize) };
    Ok(slice.to_vec())
}

#[cfg(not(windows))]
fn protect_bytes(plain: &[u8]) -> Result<Vec<u8>> {
    protect_bytes_with_entropy(plain, Some(DPAPI_ENTROPY))
}

#[cfg(not(windows))]
fn protect_bytes_with_entropy(plain: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>> {
    match entropy {
        Some(ent) => Ok(plain
            .iter()
            .enumerate()
            .map(|(i, b)| b ^ ent[i % ent.len()])
            .collect()),
        None => Ok(plain.iter().map(|b| b ^ 0x5A).collect()),
    }
}

#[cfg(not(windows))]
fn unprotect_bytes(cipher: &[u8], entropy: Option<&[u8]>) -> Result<Vec<u8>> {
    protect_bytes_with_entropy(cipher, entropy)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dpapi_vault_roundtrips_and_deletes_secret_in_temp_dir() {
        let temp = std::env::temp_dir().join(format!("gitnest-dpapi-test-{}", Uuid::new_v4()));
        let vault = CredentialVault::new(temp.clone());
        let key_ref = "settings_ai_api_key_test_roundtrip";
        let secret = "sk-test-dpapi-值-123456";

        vault.save_secret(key_ref, secret).expect("save secret");
        let on_disk = fs::read(vault.secret_path(key_ref)).expect("read cipher bytes");
        assert!(
            !on_disk
                .windows(secret.len())
                .any(|w| w == secret.as_bytes())
        );
        assert_eq!(
            vault.read_secret(key_ref).expect("read secret").as_deref(),
            Some(secret)
        );
        vault.delete_secret(key_ref).expect("delete secret");
        assert_eq!(vault.read_secret(key_ref).expect("read deleted"), None);

        let _ = fs::remove_dir_all(&temp);
    }

    #[test]
    fn dpapi_vault_reads_legacy_electron_bin_secret_without_entropy() {
        let temp = std::env::temp_dir().join(format!("gitnest-dpapi-legacy-{}", Uuid::new_v4()));
        fs::create_dir_all(&temp).expect("create temp vault");
        let vault = CredentialVault::new(temp.clone());
        let key_ref = "settings_ai_api_key_legacy";
        let secret = "sk-legacy-electron-safe-storage";

        let legacy_cipher =
            protect_bytes_with_entropy(secret.as_bytes(), None).expect("encrypt without entropy");
        fs::write(vault.legacy_bin_path(key_ref), &legacy_cipher).expect("write legacy .bin");

        assert_eq!(
            vault
                .read_secret(key_ref)
                .expect("read legacy .bin")
                .as_deref(),
            Some(secret)
        );
        vault.delete_secret(key_ref).expect("delete legacy .bin");
        assert_eq!(vault.read_secret(key_ref).expect("confirm deleted"), None);

        let _ = fs::remove_dir_all(&temp);
    }
}
