//! Locks and unlocks the gopass age agent, the only holder of the decrypted identities.
use serde_json::{json, Value};
use tauri::{AppHandle, Manager};

async fn blocking<T: Send + 'static>(
    action: impl FnOnce() -> Result<T, String> + Send + 'static,
) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(action)
        .await
        .map_err(|e| e.to_string())?
}

#[cfg(target_os = "macos")]
mod touch {
    use block2::RcBlock;
    use objc2::runtime::Bool;
    use objc2_foundation::{NSError, NSString};
    use objc2_local_authentication::{LAContext, LAPolicy};
    use security_framework::passwords::{
        delete_generic_password, get_generic_password, set_generic_password,
    };

    const SERVICE: &str = "dev.yoophi.gopass-desktop";
    const ACCOUNT: &str = "age-passphrase";
    const POLICY: LAPolicy = LAPolicy::DeviceOwnerAuthenticationWithBiometrics;

    pub fn available() -> bool {
        unsafe { LAContext::new().canEvaluatePolicy_error(POLICY) }.is_ok()
    }

    pub fn remember(passphrase: Option<&str>) -> Result<(), String> {
        match passphrase {
            Some(value) => set_generic_password(SERVICE, ACCOUNT, value.as_bytes())
                .map_err(|e| format!("키체인에 저장하지 못했습니다: {e}")),
            None => {
                let _ = delete_generic_password(SERVICE, ACCOUNT);
                Ok(())
            }
        }
    }

    // shortcut: the keychain item is guarded by this app's Touch ID check, not bound to
    // biometrics; switch to a biometry access control once the app ships with a team signature.
    pub fn passphrase() -> Result<String, String> {
        let (sender, receiver) = std::sync::mpsc::channel();
        let reply = RcBlock::new(move |ok: Bool, _: *mut NSError| {
            let _ = sender.send(ok.as_bool());
        });
        let context = unsafe { LAContext::new() };
        unsafe {
            context.evaluatePolicy_localizedReason_reply(
                POLICY,
                &NSString::from_str("gopass 저장소 잠금 해제"),
                &reply,
            );
        }
        if !receiver.recv().unwrap_or(false) {
            return Err("Touch ID 인증을 완료하지 못했습니다.".into());
        }
        let stored = get_generic_password(SERVICE, ACCOUNT)
            .map_err(|_| "저장된 비밀번호가 없습니다. 비밀번호로 해제하세요.".to_string())?;
        String::from_utf8(stored).map_err(|e| e.to_string())
    }
}

#[tauri::command]
pub async fn lock_state() -> Result<Value, String> {
    blocking(|| {
        let locked = gopass_cli::agent_locked().map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        let biometrics = touch::available();
        #[cfg(not(target_os = "macos"))]
        let biometrics = false;
        Ok(json!({"locked": locked.unwrap_or(false), "biometrics": biometrics}))
    })
    .await
}

#[tauri::command]
pub async fn unlock(password: String, remember: bool) -> Result<(), String> {
    blocking(move || {
        gopass_cli::unlock_agent(&password).map_err(|e| e.to_string())?;
        #[cfg(target_os = "macos")]
        touch::remember(remember.then_some(password.as_str()))?;
        let _ = remember;
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn unlock_with_touch_id() -> Result<(), String> {
    #[cfg(target_os = "macos")]
    return blocking(|| gopass_cli::unlock_agent(&touch::passphrase()?).map_err(|e| e.to_string()))
        .await;
    #[cfg(not(target_os = "macos"))]
    Err("이 운영체제에서는 Touch ID를 쓸 수 없습니다.".into())
}

#[tauri::command]
pub async fn auto_lock() -> Result<u64, String> {
    blocking(|| gopass_cli::auto_lock().map_err(|e| e.to_string())).await
}

#[tauri::command]
pub async fn set_auto_lock(seconds: u64) -> Result<(), String> {
    blocking(move || gopass_cli::set_auto_lock(seconds).map_err(|e| e.to_string())).await
}

fn lock(app: &AppHandle) -> Result<(), String> {
    let locked = gopass_cli::lock_agent().map_err(|e| e.to_string());
    for window in app.webview_windows().values() {
        let _ = window.eval("window.dispatchEvent(new Event('gopass-lock'))");
    }
    locked
}

#[tauri::command]
pub async fn lock_now(app: AppHandle) -> Result<(), String> {
    blocking(move || lock(&app)).await
}

/// Starts locked, so a boot or an app restart always asks for the passphrase,
/// and locks again whenever the screen locks.
pub fn watch(app: &AppHandle) {
    if !matches!(gopass_cli::agent_locked(), Ok(Some(_))) {
        return;
    }
    let _ = gopass_cli::lock_agent();
    #[cfg(target_os = "macos")]
    {
        use objc2_foundation::{NSDistributedNotificationCenter, NSNotification, NSString};
        let app = app.clone();
        let block = block2::RcBlock::new(move |_: std::ptr::NonNull<NSNotification>| {
            let app = app.clone();
            std::thread::spawn(move || lock(&app).ok());
        });
        let observer = unsafe {
            NSDistributedNotificationCenter::defaultCenter()
                .addObserverForName_object_queue_usingBlock(
                    Some(&NSString::from_str("com.apple.screenIsLocked")),
                    None,
                    None,
                    &block,
                )
        };
        // The observer lives as long as the app does.
        std::mem::forget(observer);
    }
    #[cfg(not(target_os = "macos"))]
    let _ = app;
}
