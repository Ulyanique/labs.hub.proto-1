use crate::util::{atomic_write, private_permissions, Result};
use std::fs;
use std::path::{Path, PathBuf};

pub struct SecretFile {
    path: PathBuf,
}
impl SecretFile {
    pub fn new(directory: &Path) -> Self {
        Self {
            path: directory.join("github.secret"),
        }
    }
    pub fn load(&self) -> Result<String> {
        if !self.path.exists() {
            return Ok(String::new());
        }
        let bytes =
            fs::read(&self.path).map_err(|e| format!("Не удалось прочитать ключ GitHub: {e}"))?;
        private_permissions(&self.path);
        if bytes.is_empty() {
            return Ok(String::new());
        }
        #[cfg(windows)]
        let bytes = unprotect(&bytes).map_err(|_| {
            "Ключ защищён другим пользователем Windows. Введите его заново в настройках."
                .to_string()
        })?;
        String::from_utf8(bytes).map_err(|_| "Повреждён файл ключа GitHub".into())
    }
    pub fn save(&self, token: &str) -> Result<()> {
        if token.is_empty() {
            // Overwrite before unlinking; this is not a secure-erase guarantee on SSDs.
            if self.path.exists() {
                atomic_write(&self.path, &[])?;
                fs::remove_file(&self.path).map_err(|e| e.to_string())?;
            }
            return Ok(());
        }
        #[cfg(windows)]
        let bytes = {
            let bytes = protect(token.as_bytes())?;
            // Fail before replacing the previous secret if DPAPI cannot round-trip it.
            let checked = unprotect(&bytes)?;
            if checked != token.as_bytes() {
                return Err(
                    "Windows DPAPI вернул повреждённый ключ. Прежний токен сохранён.".into(),
                );
            }
            bytes
        };
        #[cfg(not(windows))]
        let bytes = token.as_bytes().to_vec();
        atomic_write(&self.path, &bytes)
    }
    pub fn storage_description(&self) -> &'static str {
        #[cfg(windows)]
        {
            "Windows DPAPI · только ваш пользователь"
        }
        #[cfg(not(windows))]
        {
            "Отдельный файл · права доступа 0600"
        }
    }
}

#[cfg(windows)]
#[repr(C)]
struct DataBlob {
    length: u32,
    data: *mut u8,
}
#[cfg(windows)]
fn crypt(input: &[u8], decrypt: bool) -> Result<Vec<u8>> {
    #[link(name = "crypt32")]
    extern "system" {
        fn CryptProtectData(
            input: *const DataBlob,
            description: *const u16,
            entropy: *const DataBlob,
            reserved: *mut std::ffi::c_void,
            prompt: *mut std::ffi::c_void,
            flags: u32,
            output: *mut DataBlob,
        ) -> i32;
        fn CryptUnprotectData(
            input: *const DataBlob,
            description: *mut *mut u16,
            entropy: *const DataBlob,
            reserved: *mut std::ffi::c_void,
            prompt: *mut std::ffi::c_void,
            flags: u32,
            output: *mut DataBlob,
        ) -> i32;
    }
    #[link(name = "kernel32")]
    extern "system" {
        fn LocalFree(memory: *mut std::ffi::c_void) -> *mut std::ffi::c_void;
    }
    let source = DataBlob {
        length: input.len() as u32,
        data: input.as_ptr() as *mut u8,
    };
    let mut result = DataBlob {
        length: 0,
        data: std::ptr::null_mut(),
    };
    // SAFETY: blobs point to live buffers; Crypt*Data allocates output, freed below.
    let success = unsafe {
        if decrypt {
            CryptUnprotectData(
                &source,
                std::ptr::null_mut(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                1,
                &mut result,
            )
        } else {
            CryptProtectData(
                &source,
                std::ptr::null(),
                std::ptr::null(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                1,
                &mut result,
            )
        }
    };
    if success == 0 {
        return Err("Windows не смог защитить ключ GitHub".into());
    }
    if result.length > 16 * 1024 * 1024 {
        unsafe {
            LocalFree(result.data.cast());
        }
        return Err("Некорректный размер защищённого ключа".into());
    }
    let bytes = unsafe { std::slice::from_raw_parts(result.data, result.length as usize) }.to_vec();
    unsafe {
        LocalFree(result.data.cast());
    }
    Ok(bytes)
}
#[cfg(windows)]
fn protect(input: &[u8]) -> Result<Vec<u8>> {
    crypt(input, false)
}
#[cfg(windows)]
fn unprotect(input: &[u8]) -> Result<Vec<u8>> {
    crypt(input, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn secret_roundtrip_and_clear() {
        let dir = std::env::temp_dir().join(format!(
            "labs-secret-{}",
            crate::util::random_hex(6).unwrap()
        ));
        fs::create_dir_all(&dir).unwrap();
        let secret = SecretFile::new(&dir);
        assert_eq!(secret.load().unwrap(), "");
        secret.save("github_pat_TEST_SECRET_123").unwrap();
        assert_eq!(secret.load().unwrap(), "github_pat_TEST_SECRET_123");
        secret.save("").unwrap();
        assert_eq!(secret.load().unwrap(), "");
        fs::remove_dir_all(dir).unwrap();
    }
}
