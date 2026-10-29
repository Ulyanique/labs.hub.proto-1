//! Идентификатор сборки: версия и содержимое всех вшитых файлов интерфейса.
//! Меняется вместе с ними и служит меткой кэша для CSS/JS браузера.

use crate::util::sha256;
use std::sync::OnceLock;

const UI: &[&str] = &[
    include_str!("../ui/index.html"),
    include_str!("../ui/style.css"),
    include_str!("../ui/app.js"),
    include_str!("../ui/icons.js"),
    include_str!("../ui/assets/favicon.svg"),
];

/// Короткий отпечаток вшитого интерфейса.
pub fn id() -> &'static str {
    static ID: OnceLock<String> = OnceLock::new();
    ID.get_or_init(|| {
        let mut input = format!(
            "{}\n{}\n",
            env!("CARGO_PKG_VERSION"),
            env!("CARGO_PKG_NAME")
        );
        for part in UI {
            input.push_str(part);
            input.push('\n');
        }
        sha256(input.as_bytes()).chars().take(12).collect()
    })
}

/// Версия и отпечаток для журнала запуска и интерфейса.
pub fn label() -> String {
    format!("{} ({})", env!("CARGO_PKG_VERSION"), id())
}

#[cfg(test)]
mod tests {
    #[test]
    fn build_id_is_stable_and_short() {
        let id = super::id();
        assert_eq!(id.len(), 12);
        assert!(id.bytes().all(|b| b.is_ascii_hexdigit()));
        assert_eq!(id, super::id());
        assert!(super::label().contains(id));
    }
}
