use crate::util::{kill_tree, redact, shell_command, Result};
use std::io::Read;
use std::process::{Child, Command, Stdio};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub struct Captured {
    pub success: bool,
    pub code: i32,
    pub stdout: String,
    pub stderr: String,
}

fn read_capped(reader: Option<impl Read + Send + 'static>, sender: mpsc::Sender<Vec<u8>>) {
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if let Some(reader) = reader {
            let _ = reader.take(2 * 1024 * 1024).read_to_end(&mut bytes);
        }
        let _ = sender.send(bytes);
    });
}

pub fn capture(mut command: Command, timeout: Duration, secret: &str) -> Result<Captured> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|e| format!("Не удалось запустить процесс: {e}"))?;
    let (out_tx, out_rx) = mpsc::channel();
    let (err_tx, err_rx) = mpsc::channel();
    read_capped(child.stdout.take(), out_tx);
    read_capped(child.stderr.take(), err_tx);
    let start = Instant::now();
    let status = loop {
        if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
            break status;
        }
        if start.elapsed() > timeout {
            kill_tree(&mut child);
            return Err(format!(
                "Время ожидания команды истекло ({} с). {}",
                timeout.as_secs(),
                if secret.is_empty() {
                    ""
                } else {
                    "Секреты скрыты."
                }
            ));
        }
        std::thread::sleep(Duration::from_millis(40));
    };
    let stdout = out_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_default();
    let stderr = err_rx
        .recv_timeout(Duration::from_secs(2))
        .unwrap_or_default();
    Ok(Captured {
        success: status.success(),
        code: status.code().unwrap_or(-1),
        stdout: redact(&String::from_utf8_lossy(&stdout), secret),
        stderr: redact(&String::from_utf8_lossy(&stderr), secret),
    })
}

pub fn checked(command: Command, timeout: Duration, secret: &str) -> Result<String> {
    let output = capture(command, timeout, secret)?;
    if !output.success {
        let message = if output.stderr.trim().is_empty() {
            output.stdout.trim()
        } else {
            output.stderr.trim()
        };
        return Err(format!(
            "Команда завершилась с кодом {}: {}",
            output.code,
            message.chars().take(4000).collect::<String>()
        ));
    }
    Ok(output.stdout)
}

pub fn spawn_logged(
    command: &str,
    directory: &std::path::Path,
    env: &[(String, String)],
) -> Result<Child> {
    let mut process = shell_command(command);
    process
        .current_dir(directory)
        .envs(env.iter().map(|(k, v)| (k, v)))
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    process.spawn().map_err(|e| {
        format!(
            "Не удалось запустить сервер: {e}. Проверьте команду и установленный интерпретатор."
        )
    })
}
